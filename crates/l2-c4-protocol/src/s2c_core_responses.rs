//! Canonical Lineage 2 Chronicle 4 (protocol 656) standard `S->C` encoders (`0x02..=0x95`).
//!
//! Covers missing core combat, actor, item, pledge, party, trade, friend, siege-unit, and GM view
//! packets with typed structs and exact field layouts.
//!
//! Frames are finalized with `finish(true)` (4-byte alignment plus trailing checksum
//! slot and 8-byte Blowfish block alignment), matching canonical C4 protocol 656 framing.

use crate::wire::PacketWriter;

/// One item row in `InventoryUpdate` (`0x27`) and `PetInventoryUpdate` (`0xb3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InventoryUpdateEntry {
    pub change_type: i16,
    pub item_type1: i16,
    pub object_id: i32,
    pub item_id: i32,
    pub count: i32,
    pub item_type2: i16,
    pub custom_type1: i16,
    pub is_equipped: i16,
    pub body_part: i32,
    pub enchant_level: i16,
    pub custom_type2: i16,
}

/// One item row in `GMViewItemList` (`0x94`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GmViewItemEntry {
    pub item_type1: i16,
    pub object_id: i32,
    pub item_id: i32,
    pub count: i32,
    pub item_type2: i16,
    pub custom_type1: i16,
    pub is_equipped: i16,
    pub body_part: i32,
    pub enchant_level: i16,
    pub custom_type2: i16,
}

/// One item row in `GMViewWarehouseWithdrawList` (`0x95`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GmViewWarehouseItemEntry {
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
    pub item_db_id: i32,
}

/// One row in `FriendList` (`0x7a`, canonical `dSdd` order matching `0xfa`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FriendListEntry<'a> {
    pub char_db_id: i32,
    pub name: &'a str,
    pub is_online: i32,
    pub object_id: i32,
}

/// Found payload for `PledgeExtendedInfo` (`0x84`, `cSddSddddddd`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PledgeExtendedInfo<'a> {
    pub name: &'a str,
    pub pledge_id: i32,
    pub crest_id: i32,
    pub leader_name: &'a str,
    pub level: i32,
    pub castle_id: i32,
    pub agit_id: i32,
    pub ally_id: i32,
    pub ally_crest_id: i32,
    pub rank: i32,
    pub reputation: i32,
}

/// Full payload for siege unit info packet (`0x8c`, `cddSdddddffffdddd`).
#[derive(Clone, Debug, PartialEq)]
pub struct SiegeNpcInfo<'a> {
    pub object_id: i32,
    pub npc_id: i32,
    pub name: &'a str,
    pub is_attackable: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub heading: i32,
    pub move_speed_mult: f64,
    pub attack_speed_mult: f64,
    pub collision_radius: f64,
    pub collision_height: f64,
    pub max_hp: i32,
    pub cur_hp: i32,
    pub unit_kind: i32,
    pub show_name: i32,
}

/// Full payload for `GMViewCharacterInfo` (`0x8f`, 105 body fields).
#[derive(Clone, Debug, PartialEq)]
pub struct GmViewCharacterInfo<'a> {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub heading: i32,
    pub object_id: i32,
    pub name: &'a str,
    /// Ordered 71 `d` fields (race, sex, class, level, exp, stats, vitals, inventory slots, etc.).
    pub core_d_fields: [i32; 71],
    pub move_speed_mult: f64,
    pub attack_speed_mult: f64,
    pub collision_radius: f64,
    pub collision_height: f64,
    pub hair_style: i32,
    pub hair_color: i32,
    pub face: i32,
    pub access_level: i32,
    pub title: &'a str,
    pub clan_id: i32,
    pub clan_crest_id: i32,
    pub ally_id: i32,
    pub is_noble: u8,
    pub is_hero: u8,
    pub is_private_store: u8,
    pub name_color: i32,
    pub pk_kills: i32,
    pub recommends_left: i16,
    pub recommends_have: i16,
    pub exp_unused: i32,
    pub class_id_repeat: i32,
    pub cur_cp: i32,
    pub max_cp: i32,
    pub is_mounted: u8,
    pub team_circle: u8,
    pub clan_crest_large_id: i32,
    pub is_fishing: u8,
    pub abnormal_flag: u8,
}

/// One member row in `GMViewPledgeInfo` (`0x90`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GmViewPledgeMember<'a> {
    pub name: &'a str,
    pub level: i32,
    pub class_id: i32,
    pub sex: i32,
    pub race: i32,
    pub object_id: i32,
}

/// Full payload for `GMViewPledgeInfo` (`0x90`, `cSdSSdddddddddSdddb`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GmViewPledgeInfo<'a> {
    pub target_name: &'a str,
    pub pledge_id: i32,
    pub pledge_name: &'a str,
    pub leader_name: &'a str,
    pub crest_id: i32,
    pub level: i32,
    pub castle_id: i32,
    pub agit_id: i32,
    pub rank: i32,
    pub status: i32,
    pub at_war: i32,
    pub ally_id: i32,
    pub ally_crest_id: i32,
    pub ally_name: &'a str,
    pub war_penalty: i32,
    pub crest_large_id: i32,
    pub members: &'a [GmViewPledgeMember<'a>],
}

/// One skill row in `GMViewSkillInfo` (`0x91`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GmViewSkillEntry {
    pub is_passive: i32,
    pub level: i32,
    pub skill_id: i32,
}

/// One quest row in `GMViewQuestInfo` (`0x93`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GmViewQuestEntry {
    pub quest_id: i32,
    pub state: i32,
}

/// One quest item row in `GMViewQuestInfo` (`0x93`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GmViewQuestItemEntry {
    pub item_id: i32,
    pub count: i32,
    pub unknown1: i32,
    pub unknown2: i32,
}

/// Encodes `NpcSay` (`0x02`, `cdddS`).
pub fn encode_npc_say(object_id: i32, message_type: i32, npc_id: i32, text: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x02, 20 + text.len() * 2);
    w.write_d(object_id);
    w.write_d(message_type);
    w.write_d(npc_id);
    w.write_s(text);
    w.finish(true)
}

/// Encodes `AttackOutOfRange` (`0x08`, `c`).
pub fn encode_attack_out_of_range() -> Vec<u8> {
    PacketWriter::with_capacity(0x08, 4).finish(true)
}

/// Encodes `AttackInCoolTime` (`0x09`, `c`).
pub fn encode_attack_in_cool_time() -> Vec<u8> {
    PacketWriter::with_capacity(0x09, 4).finish(true)
}

/// Encodes `AttackDeadTarget` (`0x0a`, `c`).
pub fn encode_attack_dead_target() -> Vec<u8> {
    PacketWriter::with_capacity(0x0a, 4).finish(true)
}

/// Encodes `DropItem` (`0x0c`, `cddddddddd`).
#[allow(clippy::too_many_arguments)]
pub fn encode_drop_item(
    dropper_object_id: i32,
    item_object_id: i32,
    item_id: i32,
    x: i32,
    y: i32,
    z: i32,
    stackable: i32,
    count: i32,
    reserved: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x0c, 40);
    w.write_d(dropper_object_id);
    w.write_d(item_object_id);
    w.write_d(item_id);
    w.write_d(x);
    w.write_d(y);
    w.write_d(z);
    w.write_d(stackable);
    w.write_d(count);
    w.write_d(reserved);
    w.finish(true)
}

/// Encodes game-server login abort notification (`0x14`, `c`).
pub fn encode_auth_login_abort() -> Vec<u8> {
    PacketWriter::with_capacity(0x14, 4).finish(true)
}

/// Encodes `NewCharacterSuccess` (`0x18`, `c`).
pub fn encode_new_character_success() -> Vec<u8> {
    PacketWriter::with_capacity(0x18, 4).finish(true)
}

/// Encodes `CharDeleteFail` (`0x24`, `cd`).
pub fn encode_char_delete_fail(reason_code: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x24, 8);
    w.write_d(reason_code);
    w.finish(true)
}

/// Encodes `InventoryUpdate` (`0x27`, `chb` with `hhdddhhhdhh` rows).
pub fn encode_inventory_update(items: &[InventoryUpdateEntry]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x27, 8 + items.len() * 30);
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

/// Encodes `PledgeCreateResult` (`0x31`, `cd`).
pub fn encode_pledge_create_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x31, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `PledgeWithdrawResult` (`0x34`, `cd`).
pub fn encode_pledge_withdraw_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x34, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `PledgeOustResult` (`0x35`, `cd`).
pub fn encode_pledge_oust_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x35, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `PledgeQuit` (`0x36`, `c`).
pub fn encode_pledge_quit() -> Vec<u8> {
    PacketWriter::with_capacity(0x36, 4).finish(true)
}

/// Encodes `PartyWithdrawResult` (`0x3b`, `cd`).
pub fn encode_party_withdraw_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x3b, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `PartyOustResult` (`0x3c`, `cd`).
pub fn encode_party_oust_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x3c, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `PartyDismissResult` (`0x3e`, `cd`).
pub fn encode_party_dismiss_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x3e, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `PartyDismiss` (`0x3f`, `cd`).
pub fn encode_party_dismiss(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x3f, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes server check/prompt triple (`0x40`, `cddd`).
pub fn encode_check_prompt(target_id: i32, param1: i32, param2: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x40, 16);
    w.write_d(target_id);
    w.write_d(param1);
    w.write_d(param2);
    w.finish(true)
}

/// Encodes `WarehouseResult` (`0x43`, `cd`).
pub fn encode_warehouse_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x43, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `MenuTargetUserResult` (`0x70`, `cSd`).
pub fn encode_menu_target_user_result(target_name: &str, result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x70, 12 + target_name.len() * 2);
    w.write_s(target_name);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `TradePressOtherOk` (`0x75`, `c`).
pub fn encode_trade_press_other_ok() -> Vec<u8> {
    PacketWriter::with_capacity(0x75, 4).finish(true)
}

/// Encodes `FriendAddResult` (`0x77`, `cd`).
pub fn encode_friend_add_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x77, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `FriendList` (`0x7a`, `cdb` with canonical `dSdd` rows: `[char_db_id, name, online, object_id]`).
///
/// Named distinctly from `social_responses::encode_friend_list` (`0xfa`).
pub fn encode_friend_list_0x7a(friends: &[FriendListEntry<'_>]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x7a, 12 + friends.len() * 32);
    w.write_d(friends.len() as i32);
    for f in friends {
        w.write_d(f.char_db_id);
        w.write_s(f.name);
        w.write_d(f.is_online);
        w.write_d(f.object_id);
    }
    w.finish(true)
}

/// Encodes `TradePressOwnOk` (`0x7c`, `c`).
pub fn encode_trade_press_own_ok() -> Vec<u8> {
    PacketWriter::with_capacity(0x7c, 4).finish(true)
}

/// Encodes `PledgeExtendedInfo` when absent (`0x84`, `cSd`).
pub fn encode_pledge_extended_info_missing(name: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x84, 12 + name.len() * 2);
    w.write_s(name);
    w.write_d(0);
    w.finish(true)
}

/// Encodes `PledgeExtendedInfo` (`0x84`, `cSddSddddddd`).
pub fn encode_pledge_extended_info(info: &PledgeExtendedInfo<'_>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0x84,
        48 + (info.name.len() + info.leader_name.len()) * 2,
    );
    w.write_s(info.name);
    w.write_d(info.pledge_id);
    w.write_d(info.crest_id);
    w.write_s(info.leader_name);
    w.write_d(info.level);
    w.write_d(info.castle_id);
    w.write_d(info.agit_id);
    w.write_d(info.ally_id);
    w.write_d(info.ally_crest_id);
    w.write_d(info.rank);
    w.write_d(info.reputation);
    w.finish(true)
}

/// Encodes `PledgeSetNicknameResult` (`0x87`, `cSSd`).
pub fn encode_pledge_set_nickname_result(target_name: &str, title: &str, result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x87, 16 + (target_name.len() + title.len()) * 2);
    w.write_s(target_name);
    w.write_s(title);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `IconActionResult` (`0x89`, `cd`).
pub fn encode_icon_action_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x89, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes siege unit info (`0x8c`, `cddSdddddffffdddd`).
pub fn encode_siege_npc_info(info: &SiegeNpcInfo<'_>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x8c, 96 + info.name.len() * 2);
    w.write_d(info.object_id);
    w.write_d(info.npc_id);
    w.write_s(info.name);
    w.write_d(info.is_attackable);
    w.write_d(info.x);
    w.write_d(info.y);
    w.write_d(info.z);
    w.write_d(info.heading);
    w.write_f(info.move_speed_mult);
    w.write_f(info.attack_speed_mult);
    w.write_f(info.collision_radius);
    w.write_f(info.collision_height);
    w.write_d(info.max_hp);
    w.write_d(info.cur_hp);
    w.write_d(info.unit_kind);
    w.write_d(info.show_name);
    w.finish(true)
}

/// Encodes GM `HideStatus` (`0x8d`, `cd`).
pub fn encode_hide_status(is_hidden: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x8d, 8);
    w.write_d(i32::from(is_hidden));
    w.finish(true)
}

/// Encodes `SkillAcquireStart` (`0x8e`, `c`).
pub fn encode_skill_acquire_start() -> Vec<u8> {
    PacketWriter::with_capacity(0x8e, 4).finish(true)
}

/// Encodes `GMViewCharacterInfo` (`0x8f`, exact 105-field layout).
pub fn encode_gm_view_character_info(info: &GmViewCharacterInfo<'_>) -> Vec<u8> {
    let mut w =
        PacketWriter::with_capacity(0x8f, 448 + (info.name.len() + info.title.len()) * 2);
    w.write_d(info.x);
    w.write_d(info.y);
    w.write_d(info.z);
    w.write_d(info.heading);
    w.write_d(info.object_id);
    w.write_s(info.name);
    let d = &info.core_d_fields;
    w.write_d(d[0]).write_d(d[1]).write_d(d[2]).write_d(d[3]).write_d(d[4]);
    w.write_d(d[5]).write_d(d[6]).write_d(d[7]).write_d(d[8]).write_d(d[9]);
    w.write_d(d[10]).write_d(d[11]).write_d(d[12]).write_d(d[13]).write_d(d[14]);
    w.write_d(d[15]).write_d(d[16]).write_d(d[17]).write_d(d[18]).write_d(d[19]);
    w.write_d(d[20]).write_d(d[21]).write_d(d[22]).write_d(d[23]).write_d(d[24]);
    w.write_d(d[25]).write_d(d[26]).write_d(d[27]).write_d(d[28]).write_d(d[29]);
    w.write_d(d[30]).write_d(d[31]).write_d(d[32]).write_d(d[33]).write_d(d[34]);
    w.write_d(d[35]).write_d(d[36]).write_d(d[37]).write_d(d[38]).write_d(d[39]);
    w.write_d(d[40]).write_d(d[41]).write_d(d[42]).write_d(d[43]).write_d(d[44]);
    w.write_d(d[45]).write_d(d[46]).write_d(d[47]).write_d(d[48]).write_d(d[49]);
    w.write_d(d[50]).write_d(d[51]).write_d(d[52]).write_d(d[53]).write_d(d[54]);
    w.write_d(d[55]).write_d(d[56]).write_d(d[57]).write_d(d[58]).write_d(d[59]);
    w.write_d(d[60]).write_d(d[61]).write_d(d[62]).write_d(d[63]).write_d(d[64]);
    w.write_d(d[65]).write_d(d[66]).write_d(d[67]).write_d(d[68]).write_d(d[69]);
    w.write_d(d[70]);
    w.write_f(info.move_speed_mult);
    w.write_f(info.attack_speed_mult);
    w.write_f(info.collision_radius);
    w.write_f(info.collision_height);
    w.write_d(info.hair_style);
    w.write_d(info.hair_color);
    w.write_d(info.face);
    w.write_d(info.access_level);
    w.write_s(info.title);
    w.write_d(info.clan_id);
    w.write_d(info.clan_crest_id);
    w.write_d(info.ally_id);
    w.write_c(info.is_noble);
    w.write_c(info.is_hero);
    w.write_c(info.is_private_store);
    w.write_d(info.name_color);
    w.write_d(info.pk_kills);
    w.write_h(info.recommends_left);
    w.write_h(info.recommends_have);
    w.write_d(info.exp_unused);
    w.write_d(info.class_id_repeat);
    w.write_d(info.cur_cp);
    w.write_d(info.max_cp);
    w.write_c(info.is_mounted);
    w.write_c(info.team_circle);
    w.write_d(info.clan_crest_large_id);
    w.write_c(info.is_fishing);
    w.write_c(info.abnormal_flag);
    w.finish(true)
}

/// Encodes `GMViewPledgeInfo` (`0x90`, `cSdSSdddddddddSdddb` with `Sddddd` rows).
pub fn encode_gm_view_pledge_info(info: &GmViewPledgeInfo<'_>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0x90,
        96 + (info.target_name.len()
            + info.pledge_name.len()
            + info.leader_name.len()
            + info.ally_name.len())
            * 2
            + info.members.len() * 40,
    );
    w.write_s(info.target_name);
    w.write_d(info.pledge_id);
    w.write_s(info.pledge_name);
    w.write_s(info.leader_name);
    w.write_d(info.crest_id);
    w.write_d(info.level);
    w.write_d(info.castle_id);
    w.write_d(info.agit_id);
    w.write_d(info.rank);
    w.write_d(info.status);
    w.write_d(info.at_war);
    w.write_d(info.ally_id);
    w.write_d(info.ally_crest_id);
    w.write_s(info.ally_name);
    w.write_d(info.war_penalty);
    w.write_d(info.crest_large_id);
    w.write_d(info.members.len() as i32);
    for m in info.members {
        w.write_s(m.name);
        w.write_d(m.level);
        w.write_d(m.class_id);
        w.write_d(m.sex);
        w.write_d(m.race);
        w.write_d(m.object_id);
    }
    w.finish(true)
}

/// Encodes `GMViewSkillInfo` (`0x91`, `cSdb` with `ddd` rows).
pub fn encode_gm_view_skill_info(target_name: &str, skills: &[GmViewSkillEntry]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x91, 16 + target_name.len() * 2 + skills.len() * 12);
    w.write_s(target_name);
    w.write_d(skills.len() as i32);
    for s in skills {
        w.write_d(s.is_passive);
        w.write_d(s.level);
        w.write_d(s.skill_id);
    }
    w.finish(true)
}

/// Encodes `GMViewQuestInfo` (`0x93`, `cShbhb` with `dd` quests and `dddd` quest items).
pub fn encode_gm_view_quest_info(
    target_name: &str,
    quests: &[GmViewQuestEntry],
    quest_items: &[GmViewQuestItemEntry],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0x93,
        16 + target_name.len() * 2 + quests.len() * 8 + quest_items.len() * 16,
    );
    w.write_s(target_name);
    w.write_h_u16(quests.len().min(u16::MAX as usize) as u16);
    for q in quests.iter().take(u16::MAX as usize) {
        w.write_d(q.quest_id);
        w.write_d(q.state);
    }
    w.write_h_u16(quest_items.len().min(u16::MAX as usize) as u16);
    for qi in quest_items.iter().take(u16::MAX as usize) {
        w.write_d(qi.item_id);
        w.write_d(qi.count);
        w.write_d(qi.unknown1);
        w.write_d(qi.unknown2);
    }
    w.finish(true)
}

/// Encodes `GMViewItemList` (`0x94`, `cSdhhb` with `hdddhhhdhh` rows).
pub fn encode_gm_view_item_list(
    target_name: &str,
    inventory_limit: i32,
    show_window: i16,
    items: &[GmViewItemEntry],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x94, 20 + target_name.len() * 2 + items.len() * 28);
    w.write_s(target_name);
    w.write_d(inventory_limit);
    w.write_h(show_window);
    w.write_h_u16(items.len().min(u16::MAX as usize) as u16);
    for it in items.iter().take(u16::MAX as usize) {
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

/// Encodes `GMViewWarehouseWithdrawList` (`0x95`, `cSdhb` with tagged rows: `item_type2 < 3` =>
/// 11-field `hdddhhdhhhd`, `3..=5` => compact 7-field `hdddhhd`).
pub fn encode_gm_view_warehouse_withdraw_list(
    target_name: &str,
    adena: i32,
    items: &[GmViewWarehouseItemEntry],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x95, 16 + target_name.len() * 2 + items.len() * 30);
    w.write_s(target_name);
    w.write_d(adena);
    w.write_h_u16(items.len().min(u16::MAX as usize) as u16);
    for it in items.iter().take(u16::MAX as usize) {
        w.write_h(it.item_type1);
        w.write_d(it.object_id);
        w.write_d(it.item_id);
        w.write_d(it.count);
        w.write_h(it.item_type2);
        w.write_h(it.custom_type1);
        if (0..3).contains(&it.item_type2) {
            w.write_d(it.body_part);
            w.write_h(it.enchant_level);
            w.write_h(it.custom_type2);
            w.write_h(it.unknown_flag);
        }
        w.write_d(it.item_db_id);
    }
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
    fn scalar_and_string_core_packets() {
        let npc_say = encode_npc_say(10, 0, 30001, "Hello");
        let mut r = PacketReader::new(&npc_say);
        assert_eq!(r.opcode(), Some(0x02));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (10, 0, 30001)
        );
        assert_eq!(r.read_s().unwrap(), "Hello");
        assert_eof_checksum_padded(&mut r);

        for (pkt, op) in [
            (encode_attack_out_of_range(), 0x08),
            (encode_attack_in_cool_time(), 0x09),
            (encode_attack_dead_target(), 0x0a),
            (encode_auth_login_abort(), 0x14),
            (encode_new_character_success(), 0x18),
            (encode_pledge_quit(), 0x36),
            (encode_trade_press_other_ok(), 0x75),
            (encode_trade_press_own_ok(), 0x7c),
            (encode_skill_acquire_start(), 0x8e),
        ] {
            let mut r = PacketReader::new(&pkt);
            assert_eq!(r.opcode(), Some(op));
            assert_eq!(pkt.len(), 8);
            assert_eof_checksum_padded(&mut r);
        }

        let drop_pkt = encode_drop_item(1, 2, 57, 10, 20, 30, 1, 500, 0);
        let mut r = PacketReader::new(&drop_pkt);
        assert_eq!(r.opcode(), Some(0x0c));
        for expected in [1, 2, 57, 10, 20, 30, 1, 500, 0] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        for (pkt, op, val) in [
            (encode_char_delete_fail(2), 0x24, 2),
            (encode_pledge_create_result(1), 0x31, 1),
            (encode_pledge_withdraw_result(0), 0x34, 0),
            (encode_pledge_oust_result(1), 0x35, 1),
            (encode_party_withdraw_result(1), 0x3b, 1),
            (encode_party_oust_result(1), 0x3c, 1),
            (encode_party_dismiss_result(1), 0x3e, 1),
            (encode_party_dismiss(0), 0x3f, 0),
            (encode_warehouse_result(1), 0x43, 1),
            (encode_friend_add_result(1), 0x77, 1),
            (encode_icon_action_result(4), 0x89, 4),
            (encode_hide_status(true), 0x8d, 1),
        ] {
            let mut r = PacketReader::new(&pkt);
            assert_eq!(r.opcode(), Some(op));
            assert_eq!(r.read_d().unwrap(), val);
            assert_eof_checksum_padded(&mut r);
        }

        let prompt = encode_check_prompt(1, 2, 3);
        let mut r = PacketReader::new(&prompt);
        assert_eq!(r.opcode(), Some(0x40));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (1, 2, 3)
        );
        assert_eof_checksum_padded(&mut r);

        let target_res = encode_menu_target_user_result("Alice", 0);
        let mut r = PacketReader::new(&target_res);
        assert_eq!(r.opcode(), Some(0x70));
        assert_eq!(r.read_s().unwrap(), "Alice");
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eof_checksum_padded(&mut r);

        let nick_res = encode_pledge_set_nickname_result("Alice", "Guard", 1);
        let mut r = PacketReader::new(&nick_res);
        assert_eq!(r.opcode(), Some(0x87));
        assert_eq!(r.read_s().unwrap(), "Alice");
        assert_eq!(r.read_s().unwrap(), "Guard");
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eof_checksum_padded(&mut r);
    }

    #[test]
    fn inventory_friend_pledge_siege_npc_and_gm_views() {
        let inv = encode_inventory_update(&[InventoryUpdateEntry {
            change_type: 2,
            item_type1: 0,
            object_id: 500,
            item_id: 57,
            count: 999,
            item_type2: 5,
            custom_type1: 0,
            is_equipped: 0,
            body_part: 0,
            enchant_level: 0,
            custom_type2: 0,
        }]);
        let mut r = PacketReader::new(&inv);
        assert_eq!(r.opcode(), Some(0x27));
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (2, 0));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (500, 57, 999)
        );
        assert_eq!(
            (r.read_h().unwrap(), r.read_h().unwrap(), r.read_h().unwrap()),
            (5, 0, 0)
        );
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (0, 0));
        assert_eof_checksum_padded(&mut r);

        let fl = encode_friend_list_0x7a(&[
            FriendListEntry {
                char_db_id: 42,
                name: "Bob",
                is_online: 1,
                object_id: 1009,
            },
            FriendListEntry {
                char_db_id: 77,
                name: "Offline",
                is_online: 0,
                object_id: 0,
            },
        ]);
        let mut r = PacketReader::new(&fl);
        assert_eq!(r.opcode(), Some(0x7a));
        assert_eq!(r.read_d().unwrap(), 2);
        assert_eq!(r.read_d().unwrap(), 42);
        assert_eq!(r.read_s().unwrap(), "Bob");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (1, 1009));
        assert_eq!(r.read_d().unwrap(), 77);
        assert_eq!(r.read_s().unwrap(), "Offline");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (0, 0));
        assert_eof_checksum_padded(&mut r);

        let pe_miss = encode_pledge_extended_info_missing("NoClan");
        let mut r = PacketReader::new(&pe_miss);
        assert_eq!(r.opcode(), Some(0x84));
        assert_eq!(r.read_s().unwrap(), "NoClan");
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eof_checksum_padded(&mut r);

        let pe = encode_pledge_extended_info(&PledgeExtendedInfo {
            name: "MyClan",
            pledge_id: 12,
            crest_id: 34,
            leader_name: "Boss",
            level: 5,
            castle_id: 3,
            agit_id: 0,
            ally_id: 9,
            ally_crest_id: 8,
            rank: 2,
            reputation: 1500,
        });
        let mut r = PacketReader::new(&pe);
        assert_eq!(r.opcode(), Some(0x84));
        assert_eq!(r.read_s().unwrap(), "MyClan");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (12, 34));
        assert_eq!(r.read_s().unwrap(), "Boss");
        for expected in [5, 3, 0, 9, 8, 2, 1500] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let npc = encode_siege_npc_info(&SiegeNpcInfo {
            object_id: 77,
            npc_id: 35062,
            name: "HQ",
            is_attackable: 1,
            x: 1,
            y: 2,
            z: 3,
            heading: 4,
            move_speed_mult: 1.0,
            attack_speed_mult: 1.0,
            collision_radius: 10.0,
            collision_height: 80.0,
            max_hp: 50000,
            cur_hp: 40000,
            unit_kind: 1,
            show_name: 0,
        });
        let mut r = PacketReader::new(&npc);
        assert_eq!(r.opcode(), Some(0x8c));
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (77, 35062));
        assert_eq!(r.read_s().unwrap(), "HQ");
        for expected in [1, 1, 2, 3, 4] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_f().unwrap(), 1.0);
        assert_eq!(r.read_f().unwrap(), 1.0);
        assert_eq!(r.read_f().unwrap(), 10.0);
        assert_eq!(r.read_f().unwrap(), 80.0);
        for expected in [50000, 40000, 1, 0] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let mut core_d_fields = [0i32; 71];
        core_d_fields[0] = 1;
        core_d_fields[70] = 71;
        let gm_char = encode_gm_view_character_info(&GmViewCharacterInfo {
            x: 10,
            y: 20,
            z: 30,
            heading: 40,
            object_id: 50,
            name: "GMTarget",
            core_d_fields,
            move_speed_mult: 1.2,
            attack_speed_mult: 1.3,
            collision_radius: 8.0,
            collision_height: 23.0,
            hair_style: 1,
            hair_color: 2,
            face: 3,
            access_level: 0,
            title: "Title",
            clan_id: 10,
            clan_crest_id: 11,
            ally_id: 12,
            is_noble: 1,
            is_hero: 0,
            is_private_store: 2,
            name_color: 0xffffff,
            pk_kills: 5,
            recommends_left: 3,
            recommends_have: 7,
            exp_unused: 0,
            class_id_repeat: 88,
            cur_cp: 100,
            max_cp: 200,
            is_mounted: 0,
            team_circle: 1,
            clan_crest_large_id: 99,
            is_fishing: 0,
            abnormal_flag: 4,
        });
        let mut r = PacketReader::new(&gm_char);
        assert_eq!(r.opcode(), Some(0x8f));
        for expected in [10, 20, 30, 40, 50] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "GMTarget");
        for i in 0..71 {
            assert_eq!(r.read_d().unwrap(), core_d_fields[i]);
        }
        assert_eq!(r.read_f().unwrap(), 1.2);
        assert_eq!(r.read_f().unwrap(), 1.3);
        assert_eq!(r.read_f().unwrap(), 8.0);
        assert_eq!(r.read_f().unwrap(), 23.0);
        for expected in [1, 2, 3, 0] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "Title");
        for expected in [10, 11, 12] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(
            (r.read_c().unwrap(), r.read_c().unwrap(), r.read_c().unwrap()),
            (1, 0, 2)
        );
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (0xffffff, 5));
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (3, 7));
        for expected in [0, 88, 100, 200] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!((r.read_c().unwrap(), r.read_c().unwrap()), (0, 1));
        assert_eq!(r.read_d().unwrap(), 99);
        assert_eq!((r.read_c().unwrap(), r.read_c().unwrap()), (0, 4));
        assert_eof_checksum_padded(&mut r);

        let gm_pledge = encode_gm_view_pledge_info(&GmViewPledgeInfo {
            target_name: "T",
            pledge_id: 2,
            pledge_name: "C",
            leader_name: "L",
            crest_id: 3,
            level: 4,
            castle_id: 5,
            agit_id: 6,
            rank: 7,
            status: 0,
            at_war: 1,
            ally_id: 8,
            ally_crest_id: 9,
            ally_name: "A",
            war_penalty: 0,
            crest_large_id: 10,
            members: &[GmViewPledgeMember {
                name: "Mem",
                level: 50,
                class_id: 2,
                sex: 0,
                race: 0,
                object_id: 99,
            }],
        });
        let mut r = PacketReader::new(&gm_pledge);
        assert_eq!(r.opcode(), Some(0x90));
        assert_eq!(r.read_s().unwrap(), "T");
        assert_eq!(r.read_d().unwrap(), 2);
        assert_eq!(r.read_s().unwrap(), "C");
        assert_eq!(r.read_s().unwrap(), "L");
        for expected in [3, 4, 5, 6, 7, 0, 1, 8, 9] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "A");
        for expected in [0, 10, 1] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "Mem");
        for expected in [50, 2, 0, 0, 99] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let gm_sk = encode_gm_view_skill_info(
            "T",
            &[GmViewSkillEntry {
                is_passive: 1,
                level: 5,
                skill_id: 141,
            }],
        );
        let mut r = PacketReader::new(&gm_sk);
        assert_eq!(r.opcode(), Some(0x91));
        assert_eq!(r.read_s().unwrap(), "T");
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (1, 5, 141)
        );
        assert_eof_checksum_padded(&mut r);

        let gm_q = encode_gm_view_quest_info(
            "T",
            &[GmViewQuestEntry {
                quest_id: 105,
                state: 3,
            }],
            &[GmViewQuestItemEntry {
                item_id: 750,
                count: 2,
                unknown1: 0,
                unknown2: 0,
            }],
        );
        let mut r = PacketReader::new(&gm_q);
        assert_eq!(r.opcode(), Some(0x93));
        assert_eq!(r.read_s().unwrap(), "T");
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (105, 3));
        assert_eq!(r.read_h().unwrap(), 1);
        for expected in [750, 2, 0, 0] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let gm_il = encode_gm_view_item_list(
            "T",
            80,
            1,
            &[GmViewItemEntry {
                item_type1: 0,
                object_id: 10,
                item_id: 1,
                count: 1,
                item_type2: 0,
                custom_type1: 0,
                is_equipped: 1,
                body_part: 128,
                enchant_level: 3,
                custom_type2: 0,
            }],
        );
        let mut r = PacketReader::new(&gm_il);
        assert_eq!(r.opcode(), Some(0x94));
        assert_eq!(r.read_s().unwrap(), "T");
        assert_eq!(r.read_d().unwrap(), 80);
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (1, 1));
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (10, 1, 1)
        );
        assert_eq!(
            (r.read_h().unwrap(), r.read_h().unwrap(), r.read_h().unwrap()),
            (0, 0, 1)
        );
        assert_eq!(r.read_d().unwrap(), 128);
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (3, 0));
        assert_eof_checksum_padded(&mut r);

        let gm_wh = encode_gm_view_warehouse_withdraw_list(
            "T",
            500,
            &[
                GmViewWarehouseItemEntry {
                    item_type1: 1,
                    object_id: 0,
                    item_id: 400,
                    count: 2,
                    item_type2: 1,
                    custom_type1: 0,
                    body_part: 64,
                    enchant_level: 0,
                    custom_type2: 0,
                    unknown_flag: 0,
                    item_db_id: 888,
                },
                GmViewWarehouseItemEntry {
                    item_type1: 4,
                    object_id: 1,
                    item_id: 57,
                    count: 1000,
                    item_type2: 5,
                    custom_type1: 0,
                    body_part: 0,
                    enchant_level: 0,
                    custom_type2: 0,
                    unknown_flag: 0,
                    item_db_id: 999,
                },
            ],
        );
        let mut r = PacketReader::new(&gm_wh);
        assert_eq!(r.opcode(), Some(0x95));
        assert_eq!(r.read_s().unwrap(), "T");
        assert_eq!(r.read_d().unwrap(), 500);
        // Full 11-field row for type2 == 1
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (2, 1));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (0, 400, 2)
        );
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (1, 0));
        assert_eq!(r.read_d().unwrap(), 64);
        assert_eq!(
            (r.read_h().unwrap(), r.read_h().unwrap(), r.read_h().unwrap()),
            (0, 0, 0)
        );
        assert_eq!(r.read_d().unwrap(), 888);
        // Compact 7-field row for type2 == 5
        assert_eq!(r.read_h().unwrap(), 4);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (1, 57, 1000)
        );
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (5, 0));
        assert_eq!(r.read_d().unwrap(), 999);
        assert_eof_checksum_padded(&mut r);
    }
}
