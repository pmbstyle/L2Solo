//! Lineage 2 Chronicle 4 GameServer response packet encoders (`#![forbid(unsafe_code)]`).
//!
//! Every encoder produces exact byte-for-byte wire frames matching the canonical C4 client
//! layout and `SendPacket::fetchBuffer(true)` padding.

use crate::wire::{wire_d_bounded, PacketWriter};

pub const HITFLAG_USESS: u8 = 0x10;
pub const HITFLAG_CRIT: u8 = 0x20;
pub const HITFLAG_SHLD: u8 = 0x40;
pub const HITFLAG_MISS: u8 = 0x80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackHit {
    pub target_id: i32,
    pub damage: i32,
    pub flags: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsoleParam<'a> {
    Text(&'a str),
    Int { kind: i32, value: i32 },
    Skill { id: i32, level: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SsqStatusParams {
    pub period: u8,
    pub cycle: i32,
    pub period_message: i32,
    pub remaining_message: i32,
    pub player_cabal: u8,
    pub player_seal: u8,
    pub player_stone_contrib: i32,
    pub player_adena_collect: i32,
    pub dusk_stone_score: i32,
    pub dusk_festival_score: i32,
    pub dusk_total_score: i32,
    pub dusk_percent: u8,
    pub dawn_stone_score: i32,
    pub dawn_festival_score: i32,
    pub dawn_total_score: i32,
    pub dawn_percent: u8,
}

pub fn encode_empty(opcode: u8) -> Vec<u8> {
    PacketWriter::with_capacity(opcode, 8).finish(true)
}

pub fn encode_single_d(opcode: u8, value: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(opcode, 16);
    w.write_d(value);
    w.finish(true)
}

pub fn encode_two_d(opcode: u8, a: i32, b: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(opcode, 24);
    w.write_d(a).write_d(b);
    w.finish(true)
}

pub fn encode_three_d(opcode: u8, a: i32, b: i32, c: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(opcode, 24);
    w.write_d(a).write_d(b).write_d(c);
    w.finish(true)
}

pub fn encode_four_d(opcode: u8, a: i32, b: i32, c: i32, d: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(opcode, 32);
    w.write_d(a).write_d(b).write_d(c).write_d(d);
    w.finish(true)
}

pub fn encode_five_d(opcode: u8, a: i32, b: i32, c: i32, d: i32, e: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(opcode, 32);
    w.write_d(a).write_d(b).write_d(c).write_d(d).write_d(e);
    w.finish(true)
}

pub fn encode_d_string(opcode: u8, id: i32, text: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(opcode, 24 + text.len() * 2);
    w.write_d(id).write_s(text);
    w.finish(true)
}

pub fn encode_action_failed() -> Vec<u8> {
    encode_empty(0x25)
}

/// Encodes `ConfirmDlg` (`0xed`) using the C4 656 wire layout (`cdd` + params, no trailing fields).
pub fn encode_confirm_dlg(
    message_id: i32,
    params: &[ConsoleParam<'_>],
    _time_ms: i32,
    _requester_id: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xed, 24 + params.len() * 16);
    w.write_d(message_id).write_d(params.len() as i32);
    for p in params {
        match *p {
            ConsoleParam::Text(s) => {
                w.write_d(0).write_s(s);
            }
            ConsoleParam::Int { kind, value } => {
                w.write_d(kind).write_d(value);
            }
            ConsoleParam::Skill { id, level } => {
                w.write_d(4).write_d(id).write_d(level);
            }
        }
    }
    w.finish(true)
}

pub fn encode_add_shortcut(kind: i32, slot: i32, id: i32, level: i32, unknown: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x44, 32);
    w.write_d(kind).write_d(slot).write_d(id);
    if kind == 2 {
        w.write_d(level);
    }
    w.write_d(unknown);
    w.finish(true)
}

pub fn encode_ask_for_team_up(name: &str, distribution: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x39, 24 + name.len() * 2);
    w.write_s(name).write_d(distribution);
    w.finish(true)
}

pub fn encode_ask_join_pledge(requestor_id: i32, clan_name: &str) -> Vec<u8> {
    encode_d_string(0x32, requestor_id, clan_name)
}

/// C4 Protocol 656 `AskJoinAlly` (`0xa8`, `cdSSS`): requestor object id, clan name, alliance name, requestor name.
pub fn encode_ask_join_ally(
    requestor_id: i32,
    requestor_clan_name: &str,
    ally_name: &str,
    requestor_name: &str,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0xa8,
        16 + (requestor_clan_name.len() + ally_name.len() + requestor_name.len()) * 2,
    );
    w.write_d(requestor_id)
        .write_s(requestor_clan_name)
        .write_s(ally_name)
        .write_s(requestor_name);
    w.finish(true)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_attack(
    src_id: i32,
    dest_id: i32,
    damage: i32,
    flags: u8,
    x: i32,
    y: i32,
    z: i32,
    additional_hits: &[AttackHit],
) -> Vec<u8> {
    let count = additional_hits.len().min(i16::MAX as usize);
    let mut w = PacketWriter::with_capacity(0x05, 40 + count * 9);
    w.write_d(src_id)
        .write_d(dest_id)
        .write_d(damage)
        .write_c(flags)
        .write_d(x)
        .write_d(y)
        .write_d(z)
        .write_h(count as i16);
    for hit in &additional_hits[..count] {
        w.write_d(hit.target_id)
            .write_d(hit.damage)
            .write_c(hit.flags);
    }
    w.finish(true)
}

pub fn encode_auto_attack_start(id: i32) -> Vec<u8> {
    encode_single_d(0x2b, id)
}

pub fn encode_auto_attack_stop(id: i32) -> Vec<u8> {
    encode_single_d(0x2c, id)
}

pub fn encode_auto_soul_shot(self_id: i32, enabled: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 24);
    w.write_h(0x12)
        .write_d(self_id)
        .write_d(i32::from(enabled));
    w.finish(true)
}

pub fn encode_begin_rotation(object_id: i32, heading: i32, side: i32, speed: i32) -> Vec<u8> {
    encode_four_d(0x62, object_id, heading, side, speed)
}

pub fn encode_change_wait_type(actor_id: i32, wait_type: i32, x: i32, y: i32, z: i32) -> Vec<u8> {
    encode_five_d(0x2f, actor_id, wait_type, x, y, z)
}

pub fn encode_char_create_fail(error_code: i32) -> Vec<u8> {
    encode_single_d(0x1a, error_code)
}

pub fn encode_char_create_success() -> Vec<u8> {
    encode_single_d(0x19, 1)
}

/// One starting class entry for `CharTemplates` / `NewCharacterSuccess` (`0x17`, 20 dwords).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharTemplateWire {
    pub race: i32,
    pub class_id: i32,
    pub base_str: i32,
    pub base_dex: i32,
    pub base_con: i32,
    pub base_int: i32,
    pub base_wit: i32,
    pub base_men: i32,
}

pub const CHAR_TEMPLATE_MAX_STAT: i32 = 70;
pub const CHAR_TEMPLATE_MIN_STAT: i32 = 10;

/// Canonical C4 starting class archetypes sent on `EnterCharCreation` (`0x0e` -> `0x17`).
pub const DEFAULT_CHAR_TEMPLATES: [CharTemplateWire; 9] = [
    CharTemplateWire { race: 0, class_id: 0, base_str: 40, base_dex: 30, base_con: 43, base_int: 21, base_wit: 11, base_men: 25 },
    CharTemplateWire { race: 0, class_id: 10, base_str: 22, base_dex: 21, base_con: 27, base_int: 41, base_wit: 20, base_men: 39 },
    CharTemplateWire { race: 1, class_id: 18, base_str: 36, base_dex: 35, base_con: 36, base_int: 23, base_wit: 14, base_men: 26 },
    CharTemplateWire { race: 1, class_id: 25, base_str: 21, base_dex: 24, base_con: 25, base_int: 37, base_wit: 23, base_men: 40 },
    CharTemplateWire { race: 2, class_id: 31, base_str: 41, base_dex: 34, base_con: 32, base_int: 25, base_wit: 12, base_men: 26 },
    CharTemplateWire { race: 2, class_id: 38, base_str: 23, base_dex: 23, base_con: 24, base_int: 44, base_wit: 19, base_men: 37 },
    CharTemplateWire { race: 3, class_id: 44, base_str: 40, base_dex: 26, base_con: 47, base_int: 18, base_wit: 12, base_men: 27 },
    CharTemplateWire { race: 3, class_id: 49, base_str: 27, base_dex: 24, base_con: 31, base_int: 31, base_wit: 15, base_men: 42 },
    CharTemplateWire { race: 4, class_id: 53, base_str: 39, base_dex: 29, base_con: 45, base_int: 20, base_wit: 10, base_men: 27 },
];

/// Encodes `CharTemplates` / `NewCharacterSuccess` (`0x17`) with `count` entries of 20 dwords each.
pub fn encode_char_templates_list(templates: &[CharTemplateWire]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x17, 16 + templates.len() * 80);
    w.write_d(templates.len() as i32);
    for t in templates {
        w.write_d(t.race)
            .write_d(t.class_id)
            .write_d(CHAR_TEMPLATE_MAX_STAT)
            .write_d(t.base_str)
            .write_d(CHAR_TEMPLATE_MIN_STAT)
            .write_d(CHAR_TEMPLATE_MAX_STAT)
            .write_d(t.base_dex)
            .write_d(CHAR_TEMPLATE_MIN_STAT)
            .write_d(CHAR_TEMPLATE_MAX_STAT)
            .write_d(t.base_con)
            .write_d(CHAR_TEMPLATE_MIN_STAT)
            .write_d(CHAR_TEMPLATE_MAX_STAT)
            .write_d(t.base_int)
            .write_d(CHAR_TEMPLATE_MIN_STAT)
            .write_d(CHAR_TEMPLATE_MAX_STAT)
            .write_d(t.base_wit)
            .write_d(CHAR_TEMPLATE_MIN_STAT)
            .write_d(CHAR_TEMPLATE_MAX_STAT)
            .write_d(t.base_men)
            .write_d(CHAR_TEMPLATE_MIN_STAT);
    }
    w.finish(true)
}

pub fn encode_char_templates() -> Vec<u8> {
    encode_char_templates_list(&DEFAULT_CHAR_TEMPLATES)
}

pub fn encode_choose_inventory_item(item_id: i32) -> Vec<u8> {
    encode_single_d(0x6f, item_id)
}

pub fn encode_cipher_init(xor_key: [u8; 8]) -> Vec<u8> {
    let k0 = i32::from_le_bytes([xor_key[0], xor_key[1], xor_key[2], xor_key[3]]);
    let k1 = i32::from_le_bytes([xor_key[4], xor_key[5], xor_key[6], xor_key[7]]);
    let mut w = PacketWriter::with_capacity(0x00, 24);
    w.write_c(0x01).write_d(k0).write_d(k1).write_d(0);
    w.finish(true)
}

pub fn encode_console_text(text_id: i32, params: &[ConsoleParam<'_>]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x64, 24 + params.len() * 16);
    w.write_d(text_id).write_d(params.len() as i32);
    for p in params {
        match *p {
            ConsoleParam::Text(s) => {
                w.write_d(0).write_s(s);
            }
            ConsoleParam::Int { kind, value } => {
                w.write_d(kind).write_d(value);
            }
            ConsoleParam::Skill { id, level } => {
                w.write_d(4).write_d(id).write_d(level);
            }
        }
    }
    w.finish(true)
}

pub fn encode_delete_ob(id: i32) -> Vec<u8> {
    encode_two_d(0x12, id, 0)
}

/// Encodes `TargetSelected` (`0x29`, `cddddd`) broadcast to nearby observers.
pub fn encode_target_selected(
    actor_id: i32,
    target_id: i32,
    x: i32,
    y: i32,
    z: i32,
) -> Vec<u8> {
    encode_five_d(0x29, actor_id, target_id, x, y, z)
}

pub fn encode_dest_deselected(actor_id: i32, x: i32, y: i32, z: i32) -> Vec<u8> {
    encode_five_d(0x2a, actor_id, x, y, z, 0)
}

pub fn encode_dest_selected(id: i32, lvl_diff: i16) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xa6, 16);
    w.write_d(id).write_h(lvl_diff);
    w.finish(true)
}

pub fn encode_dice(actor_id: i32, self_id: i32, number: i32, x: i32, y: i32, z: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xd4, 40);
    w.write_d(actor_id)
        .write_d(self_id)
        .write_d(number)
        .write_d(x.wrapping_sub(30))
        .write_d(y.wrapping_sub(30))
        .write_d(z);
    w.finish(true)
}

pub fn encode_die(
    id: i32,
    sweepable: bool,
    clan_hall: bool,
    castle: bool,
    headquarters: bool,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x06, 40);
    w.write_d(id)
        .write_d(1)
        .write_d(i32::from(clan_hall))
        .write_d(i32::from(castle))
        .write_d(i32::from(headquarters))
        .write_d(i32::from(sweepable))
        .write_d(0);
    w.finish(true)
}

pub fn encode_enchant_result(result: i32) -> Vec<u8> {
    encode_single_d(0x81, result)
}

/// C4 `ExFishingStart` (`0xfe:0x0013`, `chddddd`).
pub fn encode_ex_fishing_start(
    char_obj_id: i32,
    fish_type: i32,
    x: i32,
    y: i32,
    z: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 32);
    w.write_h(0x13)
        .write_d(char_obj_id)
        .write_d(fish_type)
        .write_d(x)
        .write_d(y)
        .write_d(z);
    w.finish(true)
}

pub fn encode_ex_fishing_end(char_obj_id: i32, is_win: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 16);
    w.write_h(0x14)
        .write_d(char_obj_id)
        .write_c(u8::from(is_win));
    w.finish(true)
}

/// C4 `ExFishingStartCombat` (`0xfe:0x0015`, `chdddcc`).
pub fn encode_ex_fishing_start_combat(
    char_obj_id: i32,
    time_sec: i32,
    hp: i32,
    mode: u8,
    lure_type: u8,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 24);
    w.write_h(0x15)
        .write_d(char_obj_id)
        .write_d(time_sec)
        .write_d(hp)
        .write_c(mode)
        .write_c(lure_type);
    w.finish(true)
}

/// C4 `ExFishingHpRegen` (`0xfe:0x0016`, `chdddcccd`).
#[allow(clippy::too_many_arguments)]
pub fn encode_ex_fishing_hp_regen(
    char_obj_id: i32,
    time_sec: i32,
    fish_hp: i32,
    hp_mode: u8,
    good_use: u8,
    anim: u8,
    penalty: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 32);
    w.write_h(0x16)
        .write_d(char_obj_id)
        .write_d(time_sec)
        .write_d(fish_hp)
        .write_c(hp_mode)
        .write_c(good_use)
        .write_c(anim)
        .write_d(penalty);
    w.finish(true)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_ex_storage_max_count(
    inventory: i32,
    warehouse: i32,
    clan_warehouse: i32,
    private_sell: i32,
    private_buy: i32,
    dwarf_recipe: i32,
    common_recipe: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 48);
    w.write_h(0x2e)
        .write_d(inventory)
        .write_d(warehouse)
        .write_d(clan_warehouse)
        .write_d(private_sell)
        .write_d(private_buy)
        .write_d(dwarf_recipe)
        .write_d(common_recipe);
    w.finish(true)
}

/// One entry in C4 `ExEnchantSkillList` (`0xfe:0x17`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnchantSkillListEntry {
    pub skill_id: i32,
    pub skill_level: i32,
    pub sp_cost: i32,
    pub exp_cost: i64,
}

/// One item requirement row in C4 `ExEnchantSkillInfo` (`0xfe:0x18`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnchantSkillRequirement {
    pub req_type: i32,
    pub item_id: i32,
    pub count: i32,
    pub unk: i32,
}

/// Encodes C4 `ExEnchantSkillList` (`0xfe`, sub-opcode `0x17`, `chdb` + `count * dddd`).
pub fn encode_ex_enchant_skill_list(entries: &[EnchantSkillListEntry]) -> Vec<u8> {
    let count_i32 = i32::try_from(entries.len()).unwrap_or(i32::MAX);
    let count = usize::try_from(count_i32).unwrap_or(0);
    let mut w = PacketWriter::with_capacity(0xfe, 12 + count * 16);
    w.write_h(0x17).write_d(count_i32);
    for e in &entries[..count] {
        w.write_d(e.skill_id)
            .write_d(e.skill_level)
            .write_d(e.sp_cost)
            .write_d(e.exp_cost.clamp(0, i64::from(i32::MAX)) as i32);
    }
    w.finish(true)
}

/// Encodes C4 `ExEnchantSkillInfo` (`0xfe`, sub-opcode `0x18`, `chddddddb` + `count * dddd`).
pub fn encode_ex_enchant_skill_info(
    skill_id: i32,
    skill_level: i32,
    sp_cost: i32,
    exp_cost: i64,
    rate_pct: i32,
    reqs: &[EnchantSkillRequirement],
) -> Vec<u8> {
    let count_i32 = i32::try_from(reqs.len()).unwrap_or(i32::MAX);
    let count = usize::try_from(count_i32).unwrap_or(0);
    let mut w = PacketWriter::with_capacity(0xfe, 28 + count * 16);
    w.write_h(0x18)
        .write_d(skill_id)
        .write_d(skill_level)
        .write_d(sp_cost)
        .write_d(exp_cost.clamp(0, i64::from(i32::MAX)) as i32)
        .write_d(rate_pct)
        .write_d(count_i32);
    for req in &reqs[..count] {
        w.write_d(req.req_type)
            .write_d(req.item_id)
            .write_d(req.count)
            .write_d(req.unk);
    }
    w.finish(true)
}

pub fn encode_join_party(response: i32) -> Vec<u8> {
    encode_single_d(0x3a, response)
}

pub fn encode_join_pledge(clan_id: i32) -> Vec<u8> {
    encode_single_d(0x33, clan_id)
}

pub fn encode_logout_success() -> Vec<u8> {
    encode_empty(0x7e)
}

pub fn encode_magic_skill_canceld(object_id: i32) -> Vec<u8> {
    encode_single_d(0x49, object_id)
}

pub fn encode_magic_skill_launched(
    actor_id: i32,
    skill_id: i32,
    level: i32,
    target_ids: &[i32],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x76, 32 + target_ids.len() * 4);
    w.write_d(actor_id)
        .write_d(skill_id)
        .write_d(level)
        .write_d(i32::try_from(target_ids.len()).unwrap_or(i32::MAX));
    for &tid in target_ids {
        w.write_d(tid);
    }
    w.finish(true)
}

pub fn encode_manage_pledge_power(privileges: i32) -> Vec<u8> {
    encode_three_d(0x30, 0, 0, privileges)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_move_to_location(
    actor_id: i32,
    to_x: i32,
    to_y: i32,
    to_z: i32,
    from_x: i32,
    from_y: i32,
    from_z: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x01, 40);
    w.write_d(actor_id)
        .write_d(to_x)
        .write_d(to_y)
        .write_d(to_z)
        .write_d(from_x)
        .write_d(from_y)
        .write_d(from_z);
    w.finish(true)
}

pub fn encode_move_to_pawn(
    src_id: i32,
    dst_id: i32,
    distance: i32,
    from_x: i32,
    from_y: i32,
    from_z: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x60, 32);
    w.write_d(src_id)
        .write_d(dst_id)
        .write_d(distance)
        .write_d(from_x)
        .write_d(from_y)
        .write_d(from_z);
    w.finish(true)
}

/// `entries`: flat `[id0, x0, y0, z0, ...]`.
pub fn encode_party_member_position(entries: &[i32]) -> Vec<u8> {
    let count = entries.len() / 4;
    let mut w = PacketWriter::with_capacity(0xa7, 16 + count * 16);
    w.write_d(count as i32);
    for quad in entries.as_chunks::<4>().0 {
        w.write_d(quad[0])
            .write_d(quad[1])
            .write_d(quad[2])
            .write_d(quad[3]);
    }
    w.finish(true)
}

pub fn encode_party_small_window_delete_all() -> Vec<u8> {
    encode_empty(0x50)
}

pub fn encode_pet_status_show(summon_type: i32) -> Vec<u8> {
    encode_single_d(0xb0, summon_type)
}

/// Encodes C4 `PetDelete` (`0xb6`): removes a pet/summon entry from the owner's pet UI.
pub fn encode_pet_delete(summon_type: i32, object_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xb6, 12);
    w.write_d(summon_type).write_d(object_id);
    w.finish(true)
}

pub fn encode_pickup_item(actor_id: i32, item_id: i32, x: i32, y: i32, z: i32) -> Vec<u8> {
    encode_five_d(0x0d, actor_id, item_id, x, y, z)
}

pub fn encode_play_sound(sound: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x98, 48 + sound.len() * 2);
    w.write_d(0)
        .write_s(sound)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0);
    w.finish(true)
}

pub fn encode_pledge_crest(crest_id: i32, bytes: &[u8]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x6c, 24 + bytes.len());
    w.write_d(crest_id)
        .write_d(bytes.len() as i32)
        .write_b(bytes);
    w.finish(true)
}

/// C4 Protocol 656 `AllyCrest` (`0xae`): crest id, byte length, and raw crest payload.
pub fn encode_ally_crest(crest_id: i32, bytes: &[u8]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xae, 24 + bytes.len());
    w.write_d(crest_id)
        .write_d(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
        .write_b(bytes);
    w.finish(true)
}

pub fn encode_pledge_info(clan_id: i32, clan_name: &str, ally_name: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x83, 24 + (clan_name.len() + ally_name.len()) * 2);
    w.write_d(clan_id).write_s(clan_name).write_s(ally_name);
    w.finish(true)
}

pub fn encode_pledge_show_member_list_delete(name: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x56, 16 + name.len() * 2);
    w.write_s(name);
    w.finish(true)
}

pub fn encode_pledge_show_member_list_delete_all() -> Vec<u8> {
    encode_empty(0x82)
}

pub fn encode_private_store_buy_msg(actor_id: i32, title: &str) -> Vec<u8> {
    encode_d_string(0xb9, actor_id, title)
}

pub fn encode_private_store_msg(actor_id: i32, title: &str) -> Vec<u8> {
    encode_d_string(0x9c, actor_id, title)
}

pub fn encode_radar_control(show_radar: i32, kind: i32, x: i32, y: i32, z: i32) -> Vec<u8> {
    encode_five_d(0xeb, show_radar, kind, x, y, z)
}

pub fn encode_recipe_shop_msg(actor_id: i32, title: &str) -> Vec<u8> {
    encode_d_string(0xdb, actor_id, title)
}

pub fn encode_char_delete_ok() -> Vec<u8> {
    encode_empty(0x23)
}

/// C4 `RestartResponse` (`0x5f`, `cdS`).
pub fn encode_restart() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x5f, 16);
    w.write_d(1).write_s("");
    w.finish(true)
}

/// Encodes `RestartResponse(ok = 0)` (`0x5f`, `cdS`) to deny restart inside active `no_restart` zones.
pub fn encode_restart_denied() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x5f, 16);
    w.write_d(0).write_s("");
    w.finish(true)
}

pub fn encode_revive(id: i32) -> Vec<u8> {
    encode_single_d(0x07, id)
}

pub fn encode_ride(actor_id: i32, mounted: bool, npc_id: i32) -> Vec<u8> {
    let effective_npc = if mounted { npc_id } else { 0 };
    let ride_type = if effective_npc == 12621 {
        2
    } else if mounted {
        1
    } else {
        0
    };
    encode_four_d(
        0x86,
        actor_id,
        i32::from(mounted),
        ride_type,
        1_000_000i32.wrapping_add(effective_npc),
    )
}

pub fn encode_short_buff_status_update(skill_id: i32, level: i32, duration: i32) -> Vec<u8> {
    encode_three_d(0xf4, skill_id, level, duration)
}

pub fn encode_show_calculator(self_id: i32) -> Vec<u8> {
    encode_single_d(0xdc, self_id)
}

/// C4 `ShowMiniMap` (`0x9d`, `cdc`): map item id and Seven Signs period byte.
pub fn encode_show_map(self_id: i32) -> Vec<u8> {
    encode_show_map_with_period(self_id, 0)
}

/// C4 `ShowMiniMap` (`0x9d`, `cdc`) with explicit Seven Signs period byte.
pub fn encode_show_map_with_period(self_id: i32, seven_signs_period: u8) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x9d, 16);
    w.write_d(self_id).write_c(seven_signs_period);
    w.finish(true)
}

pub fn encode_show_xmas_seal(self_id: i32) -> Vec<u8> {
    encode_single_d(0xf2, self_id)
}

/// C4 `SignsSky` (`0xf8`, `ccc`): winner byte (`0` normal, `1` dusk, `2` dawn) and sky flag (`1`).
pub fn encode_signs_sky(winner: i32) -> Vec<u8> {
    let winner_byte = match winner {
        1 => 1u8,
        2 => 2u8,
        _ => 0u8,
    };
    let mut w = PacketWriter::with_capacity(0xf8, 16);
    w.write_c(winner_byte).write_c(1);
    w.finish(true)
}

/// `entries`: flat `[id0, level0, durationSec0, remainingSec0, ...]`.
pub fn encode_skill_cool_time(entries: &[i32]) -> Vec<u8> {
    let count = entries.len() / 4;
    let mut w = PacketWriter::with_capacity(0xc1, 16 + count * 16);
    w.write_d(count as i32);
    for quad in entries.as_chunks::<4>().0 {
        w.write_d(quad[0])
            .write_d(quad[1])
            .write_d(quad[2])
            .write_d(quad[3]);
    }
    w.finish(true)
}

pub fn encode_skill_duration_bar(hit_time: i32, color: i32, max_time: i32) -> Vec<u8> {
    encode_three_d(0x6d, color, hit_time, max_time)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_skill_started(
    actor_id: i32,
    target_id: i32,
    skill_id: i32,
    level: i32,
    hit_time: i32,
    reuse_time: i32,
    x: i32,
    y: i32,
    z: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x48, 56);
    w.write_d(actor_id)
        .write_d(target_id)
        .write_d(skill_id)
        .write_d(level)
        .write_d(hit_time)
        .write_d(reuse_time)
        .write_d(x)
        .write_d(y)
        .write_d(z)
        .write_h(0)
        .write_h(0);
    w.finish(true)
}

pub fn encode_social_action(id: i32, action_id: i32) -> Vec<u8> {
    encode_two_d(0x2d, id, action_id)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_spawn_item(
    id: i32,
    self_id: i32,
    x: i32,
    y: i32,
    z: i32,
    stackable: i32,
    amount: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x0b, 48);
    w.write_d(id)
        .write_d(self_id)
        .write_d(x)
        .write_d(y)
        .write_d(z)
        .write_d(stackable)
        .write_d(amount)
        .write_d(0);
    w.finish(true)
}

pub fn encode_speak(actor_id: i32, kind: i32, name: &str, text: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x4a, 24 + (name.len() + text.len()) * 2);
    w.write_d(actor_id)
        .write_d(kind)
        .write_s(name)
        .write_s(text);
    w.finish(true)
}

pub fn encode_ssq_status(p: &SsqStatusParams) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xf5, 64);
    w.write_c(1)
        .write_c(p.period)
        .write_d(p.cycle)
        .write_d(p.period_message)
        .write_d(p.remaining_message)
        .write_c(p.player_cabal)
        .write_c(p.player_seal)
        .write_d(p.player_stone_contrib)
        .write_d(p.player_adena_collect)
        .write_d(p.dusk_stone_score)
        .write_d(p.dusk_festival_score)
        .write_d(p.dusk_total_score)
        .write_c(p.dusk_percent)
        .write_d(p.dawn_stone_score)
        .write_d(p.dawn_festival_score)
        .write_d(p.dawn_total_score)
        .write_c(p.dawn_percent);
    w.finish(true)
}

/// `attr_ids` and `attr_values` must have identical length; values are clamped via `wire_d_bounded`.
pub fn encode_status_update(id: i32, attr_ids: &[i32], attr_values: &[f64]) -> Vec<u8> {
    let count = attr_ids.len().min(attr_values.len());
    let mut w = PacketWriter::with_capacity(0x0e, 24 + count * 8);
    w.write_d(id).write_d(count as i32);
    for i in 0..count {
        w.write_d(attr_ids[i])
            .write_d_u32(wire_d_bounded(attr_values[i]));
    }
    w.finish(true)
}

pub fn encode_stop_move(id: i32, x: i32, y: i32, z: i32, head: i32) -> Vec<u8> {
    encode_five_d(0x47, id, x, y, z, head)
}

/// C4 `StopRotation` (`0x63`, `cdddd`).
pub fn encode_stop_rotation(object_id: i32, heading: i32, speed: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x63, 24);
    w.write_d(object_id)
        .write_d(heading)
        .write_d(speed)
        .write_d(0);
    w.finish(true)
}

pub fn encode_sunrise() -> Vec<u8> {
    encode_empty(0x1c)
}

pub fn encode_sunset() -> Vec<u8> {
    encode_empty(0x1d)
}

pub fn encode_teleport_to_location(id: i32, x: i32, y: i32, z: i32, fast_tp: bool) -> Vec<u8> {
    encode_five_d(0x28, id, x, y, z, i32::from(fast_tp))
}

pub fn encode_trade_done(result: bool) -> Vec<u8> {
    encode_single_d(0x22, i32::from(result))
}

/// C4 `SendTradeRequest` (0x5e): object id of the player requesting the trade.
pub fn encode_send_trade_request(sender_id: i32) -> Vec<u8> {
    encode_single_d(0x5e, sender_id)
}

pub fn encode_validate_location(id: i32, x: i32, y: i32, z: i32, head: i32) -> Vec<u8> {
    encode_five_d(0x61, id, x, y, z, head)
}

pub fn encode_walk_and_run(creature_id: i32, movement: i32) -> Vec<u8> {
    encode_three_d(0x2e, creature_id, movement, 0)
}

/// C4 `ExOlympiadUserInfo` (`0xfe:0x29`).
#[allow(clippy::too_many_arguments)]
pub fn encode_ex_olympiad_user_info(
    side: u8,
    object_id: i32,
    name: &str,
    class_id: i32,
    cur_hp: i32,
    max_hp: i32,
    cur_cp: i32,
    max_cp: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 48 + name.len() * 2);
    w.write_h(0x29)
        .write_c(side)
        .write_d(object_id)
        .write_s(name)
        .write_d(class_id)
        .write_d(cur_hp)
        .write_d(max_hp)
        .write_d(cur_cp)
        .write_d(max_cp);
    w.finish(true)
}

/// C4 `ExOlympiadSpelledInfo` (`0xfe:0x2a`).
/// Each effect tuple is `(skill_id, level, duration_seconds)`.
pub fn encode_ex_olympiad_spelled_info(object_id: i32, effects: &[(i32, i16, i32)]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 16 + effects.len() * 10);
    w.write_h(0x2a)
        .write_d(object_id)
        .write_d(i32::try_from(effects.len()).unwrap_or(i32::MAX));
    for &(skill_id, level, duration_secs) in effects {
        w.write_d(skill_id)
            .write_h(level)
            .write_d(duration_secs);
    }
    w.finish(true)
}

/// C4 `ExOlympiadMode` (`0xfe:0x2b`): `0` exit, `1` fighter, `2` non-classed, `3` observer.
pub fn encode_ex_olympiad_mode(mode: u8) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 8);
    w.write_h(0x2b).write_c(mode);
    w.finish(true)
}

/// C4 `ExOlympiadMatchEnd` (`0xfe:0x2c`).
pub fn encode_ex_olympiad_match_end() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 8);
    w.write_h(0x2c);
    w.finish(true)
}

/// C4 `ObservationMode` (`0xdf`, `cddddd`): `(x, y, z, yaw, pitch)`.
pub fn encode_observation_mode(x: i32, y: i32, z: i32) -> Vec<u8> {
    encode_five_d(0xdf, x, y, z, 0, 0)
}

/// C4 `ObservationReturn` (`0xe0`).
pub fn encode_observation_return(x: i32, y: i32, z: i32) -> Vec<u8> {
    encode_three_d(0xe0, x, y, z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketReader;

    #[test]
    fn encode_olympiad_and_observation_exact_layouts() {
        let info = encode_ex_olympiad_user_info(1, 42, "HeroA", 88, 1500, 2000, 500, 800);
        let mut r = PacketReader::new(&info);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h().unwrap(), 0x29);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 42);
        assert_eq!(r.read_s().unwrap(), "HeroA");
        assert_eq!(r.read_d().unwrap(), 88);
        assert_eq!(r.read_d().unwrap(), 1500);
        assert_eq!(r.read_d().unwrap(), 2000);
        assert_eq!(r.read_d().unwrap(), 500);
        assert_eq!(r.read_d().unwrap(), 800);

        let spelled = encode_ex_olympiad_spelled_info(42, &[(1204, 2, 120)]);
        let mut sr = PacketReader::new(&spelled);
        assert_eq!(sr.opcode(), Some(0xfe));
        assert_eq!(sr.read_h().unwrap(), 0x2a);
        assert_eq!(sr.read_d().unwrap(), 42);
        assert_eq!(sr.read_d().unwrap(), 1);
        assert_eq!(sr.read_d().unwrap(), 1204);
        assert_eq!(sr.read_h().unwrap(), 2);
        assert_eq!(sr.read_d().unwrap(), 120);

        let mode = encode_ex_olympiad_mode(3);
        let mut mr = PacketReader::new(&mode);
        assert_eq!(mr.opcode(), Some(0xfe));
        assert_eq!(mr.read_h().unwrap(), 0x2b);
        assert_eq!(mr.read_c().unwrap(), 3);

        let end = encode_ex_olympiad_match_end();
        let mut er = PacketReader::new(&end);
        assert_eq!(er.opcode(), Some(0xfe));
        assert_eq!(er.read_h().unwrap(), 0x2c);

        let obs = encode_observation_mode(-20814, -21439, -2990);
        let mut or_ = PacketReader::new(&obs);
        assert_eq!(or_.opcode(), Some(0xdf));
        assert_eq!(or_.read_d().unwrap(), -20814);
        assert_eq!(or_.read_d().unwrap(), -21439);
        assert_eq!(or_.read_d().unwrap(), -2990);
        assert_eq!(or_.read_d().unwrap(), 0);
        assert_eq!(or_.read_d().unwrap(), 0);

        let ci = encode_cipher_init([1, 2, 3, 4, 5, 6, 7, 8]);
        let mut cir = PacketReader::new(&ci);
        assert_eq!(cir.opcode(), Some(0x00));
        assert_eq!(cir.read_c().unwrap(), 1);
        assert_eq!(cir.read_d().unwrap(), i32::from_le_bytes([1, 2, 3, 4]));
        assert_eq!(cir.read_d().unwrap(), i32::from_le_bytes([5, 6, 7, 8]));
        assert_eq!(cir.read_d().unwrap(), 0);

        for (pkt, expected_ok) in [(encode_restart(), 1), (encode_restart_denied(), 0)] {
            let mut rsr = PacketReader::new(&pkt);
            assert_eq!(rsr.opcode(), Some(0x5f));
            assert_eq!(rsr.read_d().unwrap(), expected_ok);
            assert_eq!(rsr.read_s().unwrap(), "");
        }

        let sr = encode_stop_rotation(77, 16384, 300);
        let mut srr = PacketReader::new(&sr);
        assert_eq!(srr.opcode(), Some(0x63));
        assert_eq!(srr.read_d().unwrap(), 77);
        assert_eq!(srr.read_d().unwrap(), 16384);
        assert_eq!(srr.read_d().unwrap(), 300);
        assert_eq!(srr.read_d().unwrap(), 0);

        let sm = encode_show_map_with_period(1665, 2);
        let mut smr = PacketReader::new(&sm);
        assert_eq!(smr.opcode(), Some(0x9d));
        assert_eq!(smr.read_d().unwrap(), 1665);
        assert_eq!(smr.read_c().unwrap(), 2);

        for (winner, expected_byte) in [(0, 0u8), (1, 1), (2, 2), (99, 0)] {
            let sky = encode_signs_sky(winner);
            let mut skr = PacketReader::new(&sky);
            assert_eq!(skr.opcode(), Some(0xf8));
            assert_eq!(skr.read_c().unwrap(), expected_byte);
            assert_eq!(skr.read_c().unwrap(), 1);
        }

        let ret = encode_observation_return(147472, -55232, -2728);
        let mut rr = PacketReader::new(&ret);
        assert_eq!(rr.opcode(), Some(0xe0));
        assert_eq!(rr.read_d().unwrap(), 147472);
        assert_eq!(rr.read_d().unwrap(), -55232);
        assert_eq!(rr.read_d().unwrap(), -2728);

        // ConfirmDlg (0xed): C4 656 writes cdd + params without trailing duration/requester dwords.
        let dlg_empty = encode_confirm_dlg(614, &[], 30_000, 99);
        assert_eq!(dlg_empty.len(), 16);
        let mut der = PacketReader::new(&dlg_empty);
        assert_eq!(der.opcode(), Some(0xed));
        assert_eq!(der.read_d().unwrap(), 614);
        assert_eq!(der.read_d().unwrap(), 0);
        assert!(dlg_empty[9..].iter().all(|&b| b == 0));

        let dlg_res = encode_confirm_dlg(
            1510,
            &[
                ConsoleParam::Text("Caster"),
                ConsoleParam::Int { kind: 1, value: 50 },
            ],
            30_000,
            99,
        );
        // 1 (op) + 4 (msg) + 4 (count) + 4 (kind=0) + 14 ("Caster\0") + 4 (kind=1) + 4 (50) = 35 -> 40B padded.
        assert_eq!(dlg_res.len(), 40);
        let mut drr = PacketReader::new(&dlg_res);
        assert_eq!(drr.opcode(), Some(0xed));
        assert_eq!(drr.read_d().unwrap(), 1510);
        assert_eq!(drr.read_d().unwrap(), 2);
        assert_eq!(drr.read_d().unwrap(), 0);
        assert_eq!(drr.read_s().unwrap(), "Caster");
        assert_eq!(drr.read_d().unwrap(), 1);
        assert_eq!(drr.read_d().unwrap(), 50);
        assert!(dlg_res[35..].iter().all(|&b| b == 0));

        // CharTemplates (0x17): count=9, each entry = 20 dwords (725B + 4B checksum -> 736B padded).
        let tmpls = encode_char_templates();
        assert_eq!(tmpls.len(), 736);
        let mut tr = PacketReader::new(&tmpls);
        assert_eq!(tr.opcode(), Some(0x17));
        assert_eq!(tr.read_d().unwrap(), 9);
        let expected_pairs = [
            (0, 0, [40, 30, 43, 21, 11, 25]),
            (0, 10, [22, 21, 27, 41, 20, 39]),
            (1, 18, [36, 35, 36, 23, 14, 26]),
            (1, 25, [21, 24, 25, 37, 23, 40]),
            (2, 31, [41, 34, 32, 25, 12, 26]),
            (2, 38, [23, 23, 24, 44, 19, 37]),
            (3, 44, [40, 26, 47, 18, 12, 27]),
            (3, 49, [27, 24, 31, 31, 15, 42]),
            (4, 53, [39, 29, 45, 20, 10, 27]),
        ];
        for (race, class_id, stats) in expected_pairs {
            assert_eq!(tr.read_d().unwrap(), race);
            assert_eq!(tr.read_d().unwrap(), class_id);
            for stat in stats {
                assert_eq!(tr.read_d().unwrap(), CHAR_TEMPLATE_MAX_STAT);
                assert_eq!(tr.read_d().unwrap(), stat);
                assert_eq!(tr.read_d().unwrap(), CHAR_TEMPLATE_MIN_STAT);
            }
        }
        assert!(tmpls[725..].iter().all(|&b| b == 0));
    }

    #[test]
    fn encode_attack_and_status_update_exact_layouts() {
        let atk = encode_attack(
            10,
            20,
            150,
            HITFLAG_USESS | HITFLAG_CRIT,
            100,
            200,
            -3000,
            &[AttackHit {
                target_id: 21,
                damage: 80,
                flags: HITFLAG_MISS,
            }],
        );
        let mut r = PacketReader::new(&atk);
        assert_eq!(r.opcode(), Some(0x05));
        assert_eq!(r.read_d().unwrap(), 10);
        assert_eq!(r.read_d().unwrap(), 20);
        assert_eq!(r.read_d().unwrap(), 150);
        assert_eq!(r.read_c().unwrap(), HITFLAG_USESS | HITFLAG_CRIT);
        assert_eq!(r.read_d().unwrap(), 100);
        assert_eq!(r.read_d().unwrap(), 200);
        assert_eq!(r.read_d().unwrap(), -3000);
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 21);
        assert_eq!(r.read_d().unwrap(), 80);
        assert_eq!(r.read_c().unwrap(), HITFLAG_MISS);

        let su = encode_status_update(99, &[9, 10], &[500.9, -10.0]);
        let mut sr = PacketReader::new(&su);
        assert_eq!(sr.opcode(), Some(0x0e));
        assert_eq!(sr.read_d().unwrap(), 99);
        assert_eq!(sr.read_d().unwrap(), 2);
        assert_eq!(sr.read_d().unwrap(), 9);
        assert_eq!(sr.read_d().unwrap(), 500);
        assert_eq!(sr.read_d().unwrap(), 10);
        assert_eq!(sr.read_d().unwrap(), 0);
    }

    #[test]
    fn encode_console_text_handles_text_int_and_skill_params() {
        let buf = encode_console_text(
            1234,
            &[
                ConsoleParam::Text("Alice"),
                ConsoleParam::Int { kind: 1, value: 500 },
                ConsoleParam::Skill { id: 1204, level: 2 },
            ],
        );
        let mut r = PacketReader::new(&buf);
        assert_eq!(r.opcode(), Some(0x64));
        assert_eq!(r.read_d().unwrap(), 1234);
        assert_eq!(r.read_d().unwrap(), 3);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_s().unwrap(), "Alice");
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 500);
        assert_eq!(r.read_d().unwrap(), 4);
        assert_eq!(r.read_d().unwrap(), 1204);
        assert_eq!(r.read_d().unwrap(), 2);
    }

    #[test]
    fn encode_move_speak_and_extended_opcodes() {
        let m = encode_move_to_location(1, 10, 20, -30, 1, 2, -3);
        assert_eq!(m[0], 0x01);
        assert_eq!(m.len() % 8, 0);

        let ss = encode_auto_soul_shot(1835, true);
        let mut r = PacketReader::new(&ss);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h().unwrap(), 0x12);
        assert_eq!(r.read_d().unwrap(), 1835);
        assert_eq!(r.read_d().unwrap(), 1);

        let sp = encode_speak(7, 0, "Hero", "Hello!");
        let mut sr = PacketReader::new(&sp);
        assert_eq!(sr.opcode(), Some(0x4a));
        assert_eq!(sr.read_d().unwrap(), 7);
        assert_eq!(sr.read_d().unwrap(), 0);
        assert_eq!(sr.read_s().unwrap(), "Hero");
        assert_eq!(sr.read_s().unwrap(), "Hello!");
    }

    #[test]
    fn shortcut_cool_time_and_storage_packets_match_c4_layout() {
        // ShortCutRegister: kind/slot/id, level only for kind 2 (skill), then unknown.
        let item_shortcut = encode_add_shortcut(1, 5, 1060, 0, 0);
        let mut ir = PacketReader::new(&item_shortcut);
        assert_eq!(ir.opcode(), Some(0x44));
        assert_eq!(ir.read_d().unwrap(), 1);
        assert_eq!(ir.read_d().unwrap(), 5);
        assert_eq!(ir.read_d().unwrap(), 1060);
        assert_eq!(ir.read_d().unwrap(), 0);

        let skill_shortcut = encode_add_shortcut(2, 1, 1177, 3, 0);
        let mut sr = PacketReader::new(&skill_shortcut);
        assert_eq!(sr.opcode(), Some(0x44));
        assert_eq!(sr.read_d().unwrap(), 2);
        assert_eq!(sr.read_d().unwrap(), 1);
        assert_eq!(sr.read_d().unwrap(), 1177);
        assert_eq!(sr.read_d().unwrap(), 3, "kind 2 carries skill level");
        assert_eq!(sr.read_d().unwrap(), 0);
        // Negative control: the skill-level field must not appear for items.
        assert_eq!(item_shortcut.len(), 24, "17 bytes + alignment/checksum framing");
        assert_eq!(skill_shortcut.len(), 32, "21 bytes + 4-byte level + framing");

        // SkillCoolTime: count then [id, level, durationSec, remainingSec] quads.
        let cool = encode_skill_cool_time(&[1177, 3, 12, 7, 1204, 2, 6, 1]);
        let mut cr = PacketReader::new(&cool);
        assert_eq!(cr.opcode(), Some(0xc1));
        assert_eq!(cr.read_d().unwrap(), 2);
        for expected in [1177, 3, 12, 7, 1204, 2, 6, 1] {
            assert_eq!(cr.read_d().unwrap(), expected);
        }
        let empty_cool = encode_skill_cool_time(&[]);
        assert_eq!(PacketReader::new(&empty_cool).read_d().unwrap(), 0);
        assert_ne!(cool[1..5], empty_cool[1..5]);

        // ExStorageMaxCount: FE 2E + 7 limit dwords.
        let ex = encode_ex_storage_max_count(80, 300, 20, 3, 4, 50, 50);
        let mut er = PacketReader::new(&ex);
        assert_eq!(er.opcode(), Some(0xfe));
        assert_eq!(er.read_h().unwrap(), 0x2e);
        for expected in [80, 300, 20, 3, 4, 50, 50] {
            assert_eq!(er.read_d().unwrap(), expected);
        }
    }

    #[test]
    fn send_trade_request_and_trade_done_match_c4_layouts() {
        let req = encode_send_trade_request(2000802);
        let mut r = PacketReader::new(&req);
        assert_eq!(r.opcode(), Some(0x5e));
        assert_eq!(r.read_d().unwrap(), 2000802);

        let done = encode_trade_done(false);
        assert_eq!(done[0], 0x22);
        assert_eq!(PacketReader::new(&done).read_d().unwrap(), 0);
        let done_ok = encode_trade_done(true);
        assert_eq!(done_ok[0], 0x22);
        assert_eq!(PacketReader::new(&done_ok).read_d().unwrap(), 1);
    }

    #[test]
    fn encode_ex_enchant_skill_packets_match_c4_layouts() {
        let list = encode_ex_enchant_skill_list(&[EnchantSkillListEntry {
            skill_id: 1230,
            skill_level: 101,
            sp_cost: 550_000,
            exp_cost: 5_500_000,
        }]);
        let mut r = PacketReader::new(&list);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h().unwrap(), 0x17);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1230);
        assert_eq!(r.read_d().unwrap(), 101);
        assert_eq!(r.read_d().unwrap(), 550_000);
        assert_eq!(r.read_d().unwrap(), 5_500_000);
        // Header (3B) + count (4B) + 1 entry (16B) = 23B -> padded to 32B (8B checksum block, all zeros).
        assert_eq!(r.offset(), 23);
        assert_eq!(list.len(), 32);
        assert!(list[23..].iter().all(|&b| b == 0));

        let info = encode_ex_enchant_skill_info(
            1230,
            101,
            550_000,
            5_500_000,
            92,
            &[EnchantSkillRequirement {
                req_type: 4,
                item_id: 6622,
                count: 1,
                unk: 0,
            }],
        );
        let mut ir = PacketReader::new(&info);
        assert_eq!(ir.opcode(), Some(0xfe));
        assert_eq!(ir.read_h().unwrap(), 0x18);
        assert_eq!(ir.read_d().unwrap(), 1230);
        assert_eq!(ir.read_d().unwrap(), 101);
        assert_eq!(ir.read_d().unwrap(), 550_000);
        assert_eq!(ir.read_d().unwrap(), 5_500_000);
        assert_eq!(ir.read_d().unwrap(), 92);
        assert_eq!(ir.read_d().unwrap(), 1);
        assert_eq!(ir.read_d().unwrap(), 4);
        assert_eq!(ir.read_d().unwrap(), 6622);
        assert_eq!(ir.read_d().unwrap(), 1);
        assert_eq!(ir.read_d().unwrap(), 0);
        // Header (3B) + 6 dwords (24B) + 1 req (16B) = 43B -> padded to 48B (all zeros).
        assert_eq!(ir.offset(), 43);
        assert_eq!(info.len(), 48);
        assert!(info[43..].iter().all(|&b| b == 0));
    }

    #[test]
    fn ex_fishing_packets_match_c4_extended_layouts() {
        let start = encode_ex_fishing_start(101, 0, -82_000, 248_000, -3_850);
        let mut r = PacketReader::new(&start);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h().unwrap(), 0x13);
        assert_eq!(r.read_d().unwrap(), 101);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), -82_000);
        assert_eq!(r.read_d().unwrap(), 248_000);
        assert_eq!(r.read_d().unwrap(), -3_850);

        let end = encode_ex_fishing_end(101, true);
        let mut er = PacketReader::new(&end);
        assert_eq!(er.opcode(), Some(0xfe));
        assert_eq!(er.read_h().unwrap(), 0x14);
        assert_eq!(er.read_d().unwrap(), 101);
        assert_eq!(er.read_c().unwrap(), 1);

        let combat = encode_ex_fishing_start_combat(101, 60, 300, 1, 0);
        let mut cr = PacketReader::new(&combat);
        assert_eq!(cr.opcode(), Some(0xfe));
        assert_eq!(cr.read_h().unwrap(), 0x15);
        assert_eq!(cr.read_d().unwrap(), 101);
        assert_eq!(cr.read_d().unwrap(), 60);
        assert_eq!(cr.read_d().unwrap(), 300);
        assert_eq!(cr.read_c().unwrap(), 1);
        assert_eq!(cr.read_c().unwrap(), 0);

        let regen = encode_ex_fishing_hp_regen(101, 58, 220, 1, 2, 1, 14);
        let mut rr = PacketReader::new(&regen);
        assert_eq!(rr.opcode(), Some(0xfe));
        assert_eq!(rr.read_h().unwrap(), 0x16);
        assert_eq!(rr.read_d().unwrap(), 101);
        assert_eq!(rr.read_d().unwrap(), 58);
        assert_eq!(rr.read_d().unwrap(), 220);
        assert_eq!(rr.read_c().unwrap(), 1);
        assert_eq!(rr.read_c().unwrap(), 2);
        assert_eq!(rr.read_c().unwrap(), 1);
        assert_eq!(rr.read_d().unwrap(), 14);
    }

    #[test]
    fn alliance_response_packets_encode_c4_layout() {
        let ask = encode_ask_join_ally(777, "ClanOne", "AllyOne", "LeaderOne");
        let mut ar = PacketReader::new(&ask);
        assert_eq!(ar.opcode(), Some(0xa8));
        assert_eq!(ar.read_d().unwrap(), 777);
        assert_eq!(ar.read_s().unwrap(), "ClanOne");
        assert_eq!(ar.read_s().unwrap(), "AllyOne");
        assert_eq!(ar.read_s().unwrap(), "LeaderOne");
        assert_eq!(ar.remaining(), 7);
        assert!(ar.read_b(7).unwrap().iter().all(|&b| b == 0));

        let payload = [0x12u8, 0x34, 0x56, 0x78, 0x9a];
        let crest = encode_ally_crest(0x1000_0042, &payload);
        let mut cr = PacketReader::new(&crest);
        assert_eq!(cr.opcode(), Some(0xae));
        assert_eq!(cr.read_d().unwrap(), 0x1000_0042);
        assert_eq!(cr.read_d().unwrap(), 5);
        assert_eq!(cr.read_b(5).unwrap(), &payload);
        assert_eq!(cr.remaining(), 10); assert!(cr.read_b(10).unwrap().iter().all(|&b| b == 0));
    }

    #[test]
    fn teleport_deselect_move_to_pawn_and_play_sound_match_c4_wire() {
        let tp = encode_teleport_to_location(101, 10, -20, 30, false);
        let mut tr = PacketReader::new(&tp);
        assert_eq!(tr.opcode(), Some(0x28));
        assert_eq!(
            (
                tr.read_d().unwrap(),
                tr.read_d().unwrap(),
                tr.read_d().unwrap(),
                tr.read_d().unwrap(),
                tr.read_d().unwrap(),
            ),
            (101, 10, -20, 30, 0)
        );
        // 21B body pads to 24B + 8B checksum tail = 32B.
        assert_eq!(tp.len(), 32);
        assert_eq!(tr.remaining(), 11);
        assert!(tr.read_b(11).unwrap().iter().all(|&b| b == 0));

        let tp_fast = encode_teleport_to_location(101, 10, -20, 30, true);
        let mut tfr = PacketReader::new(&tp_fast);
        assert_eq!(tfr.opcode(), Some(0x28));
        for _ in 0..4 {
            let _ = tfr.read_d().unwrap();
        }
        assert_eq!(tfr.read_d().unwrap(), 1);
        assert_ne!(tp, tp_fast);

        let sel = encode_target_selected(101, 202, 11, 22, 33);
        let mut sr = PacketReader::new(&sel);
        assert_eq!(sr.opcode(), Some(0x29));
        assert_eq!(
            (
                sr.read_d().unwrap(),
                sr.read_d().unwrap(),
                sr.read_d().unwrap(),
                sr.read_d().unwrap(),
                sr.read_d().unwrap(),
            ),
            (101, 202, 11, 22, 33)
        );
        assert_eq!(sel.len(), 32);
        assert_eq!(sr.remaining(), 11);
        assert!(sr.read_b(11).unwrap().iter().all(|&b| b == 0));

        let desel = encode_dest_deselected(202, 11, 22, 33);
        let mut dr = PacketReader::new(&desel);
        assert_eq!(dr.opcode(), Some(0x2a));
        assert_eq!(
            (
                dr.read_d().unwrap(),
                dr.read_d().unwrap(),
                dr.read_d().unwrap(),
                dr.read_d().unwrap(),
                dr.read_d().unwrap(),
            ),
            (202, 11, 22, 33, 0)
        );
        assert_eq!(desel.len(), 32);
        assert_eq!(dr.remaining(), 11);
        assert!(dr.read_b(11).unwrap().iter().all(|&b| b == 0));

        let mtp = encode_move_to_pawn(10, 20, 54, 1, 2, 3);
        let mut mr = PacketReader::new(&mtp);
        assert_eq!(mr.opcode(), Some(0x60));
        assert_eq!(
            (
                mr.read_d().unwrap(),
                mr.read_d().unwrap(),
                mr.read_d().unwrap(),
                mr.read_d().unwrap(),
                mr.read_d().unwrap(),
                mr.read_d().unwrap(),
            ),
            (10, 20, 54, 1, 2, 3)
        );
        // 25B body pads to 28B + 4B checksum tail = 32B.
        assert_eq!(mtp.len(), 32);
        assert_eq!(mr.remaining(), 7);
        assert!(mr.read_b(7).unwrap().iter().all(|&b| b == 0));

        let snd = encode_play_sound("ItemSound.quest_accept");
        let mut sr = PacketReader::new(&snd);
        assert_eq!(sr.opcode(), Some(0x98));
        assert_eq!(sr.read_d().unwrap(), 0);
        assert_eq!(sr.read_s().unwrap(), "ItemSound.quest_accept");
        for _ in 0..6 {
            assert_eq!(sr.read_d().unwrap(), 0);
        }
        // 1 + 4 + 2*(22+1) + 6*4 = 75B body -> 76B -> +4B checksum tail = 80B.
        assert_eq!(snd.len(), 80);
        assert_eq!(sr.remaining(), 5);
        assert!(sr.read_b(5).unwrap().iter().all(|&b| b == 0));
    }
}
