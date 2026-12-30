//! Lineage 2 Chronicle 4 social, clan, party, buff, skill, quest, henna, macro, HTML,
//! and relation response packet encoders (`#![forbid(unsafe_code)]`).

use crate::game_responses::encode_five_d;
use crate::wire::PacketWriter;

/// `entries`: flat `[skill_id, level, duration, ...]`.
pub fn encode_abnormal_status_update(entries: &[i32]) -> Vec<u8> {
    let chunks = entries.as_chunks::<3>().0;
    let count = chunks.len().min(i16::MAX as usize);
    let mut w = PacketWriter::with_capacity(0x7f, 16 + count * 10);
    w.write_h(count as i16);
    for triple in &chunks[..count] {
        w.write_d(triple[0])
            .write_h(i16::try_from(triple[1].clamp(0, i32::from(i16::MAX))).unwrap_or(0))
            .write_d(triple[2]);
    }
    w.finish(true)
}

/// `entries`: flat `[skill_id, level, duration, ...]`.
pub fn encode_party_spelled(summon: i32, object_id: i32, entries: &[i32]) -> Vec<u8> {
    let count = entries.len() / 3;
    let mut w = PacketWriter::with_capacity(0xee, 24 + count * 10);
    w.write_d(summon)
        .write_d(object_id)
        .write_d(i32::try_from(count).unwrap_or(i32::MAX));
    for triple in entries.as_chunks::<3>().0 {
        w.write_d(triple[0])
            .write_h(i16::try_from(triple[1].clamp(0, i32::from(i16::MAX))).unwrap_or(0))
            .write_d(triple[2]);
    }
    w.finish(true)
}

pub fn encode_etc_status_update(
    charges: i32,
    weight_penalty: i32,
    msg_refusal: i32,
    danger_area: i32,
    expertise_penalty: i32,
) -> Vec<u8> {
    encode_five_d(
        0xf3,
        charges,
        weight_penalty,
        msg_refusal,
        danger_area,
        expertise_penalty,
    )
}

/// `rows`: flat `[owned, symbol_id, dye_self_id, dye_amount, price, ...]`.
pub fn encode_henna_equip_list(adena: i32, rows: &[i32]) -> Vec<u8> {
    encode_henna_equip_list_with_slots(adena, 3, rows)
}

/// `HennaEquipList` (`0xe2`) with explicit slot count for class tier.
pub fn encode_henna_equip_list_with_slots(adena: i32, slots: i32, rows: &[i32]) -> Vec<u8> {
    encode_henna_list_packet(0xe2, adena, slots, rows)
}

/// `HennaUnequipList` (`0xe5`) with explicit slot count for class tier.
pub fn encode_henna_unequip_list(adena: i32, slots: i32, rows: &[i32]) -> Vec<u8> {
    encode_henna_list_packet(0xe5, adena, slots, rows)
}

fn encode_henna_list_packet(opcode: u8, adena: i32, slots: i32, rows: &[i32]) -> Vec<u8> {
    let count = rows.len() / 5;
    let mut w = PacketWriter::with_capacity(opcode, 24 + count * 20);
    w.write_d(adena).write_d(slots).write_d(count as i32);
    for row in rows.as_chunks::<5>().0 {
        if row[0] != 0 {
            w.write_d(row[1])
                .write_d(row[2])
                .write_d(row[3])
                .write_d(row[4])
                .write_d(1);
        } else {
            w.write_d(0).write_d(0).write_d(0).write_d(0).write_d(0);
        }
    }
    w.finish(true)
}

/// `stats`: `[INT, STR, CON, MEN, DEX, WIT]` low bytes.
pub fn encode_henna_info(stats: [u8; 6], drawn: &[i32]) -> Vec<u8> {
    encode_henna_info_with_slots(stats, 3, drawn)
}

/// `HennaInfo` (`0xe4`) with explicit slot count for class tier.
pub fn encode_henna_info_with_slots(stats: [u8; 6], slots: i32, drawn: &[i32]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xe4, 24 + drawn.len() * 8);
    for b in stats {
        w.write_c(b);
    }
    w.write_d(slots).write_d(drawn.len() as i32);
    for &symbol_id in drawn {
        w.write_d(symbol_id).write_d(symbol_id);
    }
    w.finish(true)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_henna_item_info(
    symbol_id: i32,
    dye_self_id: i32,
    dye_amount: i32,
    price: i32,
    adena: i32,
    current_stats: [i32; 6],
    projected_bytes: [u8; 6],
) -> Vec<u8> {
    encode_henna_item_info_common(
        0xe3,
        symbol_id,
        dye_self_id,
        dye_amount,
        price,
        1,
        adena,
        current_stats,
        projected_bytes,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn encode_henna_item_info_with_able(
    symbol_id: i32,
    dye_self_id: i32,
    dye_amount: i32,
    price: i32,
    able: i32,
    adena: i32,
    current_stats: [i32; 6],
    projected_bytes: [u8; 6],
) -> Vec<u8> {
    encode_henna_item_info_common(
        0xe3,
        symbol_id,
        dye_self_id,
        dye_amount,
        price,
        able,
        adena,
        current_stats,
        projected_bytes,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn encode_henna_item_remove_info(
    symbol_id: i32,
    dye_self_id: i32,
    dye_amount: i32,
    cancel_fee: i32,
    able: i32,
    adena: i32,
    current_stats: [i32; 6],
    projected_bytes: [u8; 6],
) -> Vec<u8> {
    encode_henna_item_info_common(
        0xe6,
        symbol_id,
        dye_self_id,
        dye_amount,
        cancel_fee,
        able,
        adena,
        current_stats,
        projected_bytes,
    )
}

#[allow(clippy::too_many_arguments)]
fn encode_henna_item_info_common(
    opcode: u8,
    symbol_id: i32,
    dye_self_id: i32,
    dye_amount: i32,
    price: i32,
    able: i32,
    adena: i32,
    current_stats: [i32; 6],
    projected_bytes: [u8; 6],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(opcode, 64);
    w.write_d(symbol_id)
        .write_d(dye_self_id)
        .write_d(dye_amount)
        .write_d(price)
        .write_d(able)
        .write_d(adena);
    for i in 0..6 {
        w.write_d(current_stats[i]).write_c(projected_bytes[i]);
    }
    w.finish(true)
}

pub struct MacroCommandEntry<'a> {
    pub cmd_type: u8,
    pub d1: i32,
    pub d2: u8,
    pub command: &'a str,
}

pub struct MacroPacketEntry<'a> {
    pub id: i32,
    pub name: &'a str,
    pub descr: &'a str,
    pub acronym: &'a str,
    pub icon: u8,
    pub commands: &'a [MacroCommandEntry<'a>],
}

pub fn encode_macro_list(
    revision: i32,
    count: u8,
    entry: Option<&MacroPacketEntry<'_>>,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xe7, 64);
    w.write_c(0)
        .write_d(revision)
        .write_c(count)
        .write_c(u8::from(entry.is_some()));
    if let Some(m) = entry {
        let cmd_count = m.commands.len().min(u8::MAX as usize);
        w.write_d(m.id)
            .write_s(m.name)
            .write_s(m.descr)
            .write_s(m.acronym)
            .write_c(m.icon)
            .write_c(cmd_count as u8);
        for (idx, cmd) in m.commands[..cmd_count].iter().enumerate() {
            w.write_c((idx + 1) as u8)
                .write_c(cmd.cmd_type)
                .write_d(cmd.d1)
                .write_c(cmd.d2)
                .write_s(cmd.command);
        }
    }
    w.finish(true)
}

/// Standard C4 Community Board top navigation tab bypass strings.
pub const COMMUNITY_BOARD_TABS: [&str; 8] = [
    "bypass _bbshome",
    "bypass _bbsgetfav",
    "bypass _bbsloc",
    "bypass _bbsclan",
    "bypass _bbsmemo",
    "bypass _bbsmail",
    "bypass _bbsfriends",
    "bypass _bbsaddfav",
];

const MAX_SHOW_BOARD_HTML_UTF16: usize = 28_000;

fn truncate_utf16_chars(s: &str, max_units: usize) -> String {
    let mut units = 0usize;
    let mut out = String::with_capacity(s.len().min(max_units));
    for ch in s.chars() {
        let len = ch.len_utf16();
        if units + len > max_units {
            break;
        }
        out.push(ch);
        units += len;
    }
    out
}

/// Encodes C4 Protocol 656 `ShowBoard` (`0x6e`).
/// When `show` is `true`, includes all 8 navigation tab strings and the `"101\x08<html>"` payload.
pub fn encode_show_board(show: bool, html: &str) -> Vec<u8> {
    if !show {
        let mut w = PacketWriter::with_capacity(0x6e, 4);
        w.write_c(0);
        return w.finish(true);
    }
    let bounded = truncate_utf16_chars(html, MAX_SHOW_BOARD_HTML_UTF16);
    let payload = format!("101\x08{bounded}");
    let mut w = PacketWriter::with_capacity(0x6e, 256 + payload.len() * 2);
    w.write_c(1);
    for tab in COMMUNITY_BOARD_TABS {
        w.write_s(tab);
    }
    w.write_s(&payload);
    w.finish(true)
}

pub fn encode_npc_html(id: i32, html: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x0f, 24 + html.len() * 2);
    w.write_d(id).write_s(html).write_d(0);
    w.finish(true)
}

/// Per-member stride in `member_ints` for `PartySmallWindowAll` (`PARTY_WINDOW_INT_STRIDE = 9`):
/// `[id, cp, max_cp, hp, max_hp, mp, max_mp, lvl, class_id]`.
pub const PARTY_WINDOW_INT_STRIDE: usize = 9;

pub fn encode_party_small_window_all(
    leader_id: i32,
    distribution: i32,
    member_names: &[&str],
    member_ints: &[i32],
) -> Vec<u8> {
    let count = member_names
        .len()
        .min(member_ints.len() / PARTY_WINDOW_INT_STRIDE);
    let mut w = PacketWriter::with_capacity(0x4e, 24 + count * 64);
    w.write_d(leader_id)
        .write_d(distribution)
        .write_d(i32::try_from(count).unwrap_or(i32::MAX));
    for (i, &name) in member_names[..count].iter().enumerate() {
        let m = &member_ints[i * PARTY_WINDOW_INT_STRIDE..(i + 1) * PARTY_WINDOW_INT_STRIDE];
        w.write_d(m[0]) // id
            .write_s(name)
            .write_d(m[1]) // cp
            .write_d(m[2]) // max_cp
            .write_d(m[3]) // hp
            .write_d(m[4]) // max_hp
            .write_d(m[5]) // mp
            .write_d(m[6]) // max_mp
            .write_d(m[7]) // lvl
            .write_d(m[8]) // class_id
            .write_d(0)
            .write_d(0);
    }
    w.finish(true)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_party_small_window_update(
    id: i32,
    name: &str,
    cp: i32,
    max_cp: i32,
    hp: i32,
    max_hp: i32,
    mp: i32,
    max_mp: i32,
    lvl: i32,
    class_id: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x52, 48 + name.len() * 2);
    w.write_d(id)
        .write_s(name)
        .write_d(cp)
        .write_d(max_cp)
        .write_d(hp)
        .write_d(max_hp)
        .write_d(mp)
        .write_d(max_mp)
        .write_d(lvl)
        .write_d(class_id);
    w.finish(true)
}

/// C4 `PartySmallWindowAdd` (0x4f): leader id, loot distribution, then one
/// member row with the same layout as each `PartySmallWindowAll` row.
#[allow(clippy::too_many_arguments)]
pub fn encode_party_small_window_add(
    leader_id: i32,
    distribution: i32,
    id: i32,
    name: &str,
    cp: i32,
    max_cp: i32,
    hp: i32,
    max_hp: i32,
    mp: i32,
    max_mp: i32,
    lvl: i32,
    class_id: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x4f, 64 + name.len() * 2);
    w.write_d(leader_id)
        .write_d(distribution)
        .write_d(id)
        .write_s(name)
        .write_d(cp)
        .write_d(max_cp)
        .write_d(hp)
        .write_d(max_hp)
        .write_d(mp)
        .write_d(max_mp)
        .write_d(lvl)
        .write_d(class_id)
        .write_d(0)
        .write_d(0);
    w.finish(true)
}

/// C4 `PartySmallWindowDelete` (0x51): object id and name of the removed member.
pub fn encode_party_small_window_delete(member_id: i32, name: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x51, 24 + name.len() * 2);
    w.write_d(member_id).write_s(name);
    w.finish(true)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_pledge_show_info_update(
    clan_id: i32,
    crest_id: i32,
    level: i32,
    castle_id: i32,
    clan_hall_id: i32,
    leader_level: i32,
    dissolving: i32,
    ally_id: i32,
    ally_name: &str,
    ally_crest_id: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x88, 64 + ally_name.len() * 2);
    w.write_d(clan_id)
        .write_d(crest_id)
        .write_d(level)
        .write_d(castle_id)
        .write_d(clan_hall_id)
        .write_d(0)
        .write_d(leader_level)
        .write_d(dissolving)
        .write_d(0)
        .write_d(ally_id)
        .write_s(ally_name)
        .write_d(ally_crest_id)
        .write_d(0)
        .write_d(0);
    w.finish(true)
}

pub fn encode_pledge_show_member_list_add(
    name: &str,
    level: i32,
    class_id: i32,
    online_object_id: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x55, 32 + name.len() * 2);
    w.write_s(name)
        .write_d(level)
        .write_d(class_id)
        .write_d(0)
        .write_d(1)
        .write_d(online_object_id);
    w.finish(true)
}

pub fn encode_pledge_show_member_list_update(
    name: &str,
    level: i32,
    class_id: i32,
    online_object_id: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x54, 32 + name.len() * 2);
    w.write_s(name)
        .write_d(level)
        .write_d(class_id)
        .write_d(0)
        .write_d(1)
        .write_d(online_object_id);
    w.finish(true)
}

/// Fixed header `i32`s for `PledgeShowMemberListAll` (`PLEDGE_ALL_HEADER_INTS = 9`):
/// `[clan_id, crest_id, level, castle_id, clan_hall_id, active_level, dissolving, ally_id, ally_crest_id]`.
pub const PLEDGE_ALL_HEADER_INTS: usize = 9;
/// Per-member stride in `member_ints` (`PLEDGE_MEMBER_INT_STRIDE = 3`):
/// `[level, class_id, online_object_id]`.
pub const PLEDGE_MEMBER_INT_STRIDE: usize = 3;

pub fn encode_pledge_show_member_list_all(
    header: &[i32; PLEDGE_ALL_HEADER_INTS],
    clan_name: &str,
    leader_name: &str,
    ally_name: &str,
    member_names: &[&str],
    member_ints: &[i32],
) -> Vec<u8> {
    let count = member_names
        .len()
        .min(member_ints.len() / PLEDGE_MEMBER_INT_STRIDE);
    let mut w = PacketWriter::with_capacity(
        0x53,
        80 + (clan_name.len() + leader_name.len() + ally_name.len()) * 2 + count * 40,
    );
    w.write_d(header[0]) // clan_id
        .write_s(clan_name)
        .write_s(leader_name)
        .write_d(header[1]) // crest_id
        .write_d(header[2]) // level
        .write_d(header[3]) // castle_id
        .write_d(header[4]) // clan_hall_id
        .write_d(0)
        .write_d(header[5]) // active_level
        .write_d(header[6]) // dissolving
        .write_d(0)
        .write_d(header[7]) // ally_id
        .write_s(ally_name)
        .write_d(header[8]) // ally_crest_id
        .write_d(0)
        .write_d(i32::try_from(count).unwrap_or(i32::MAX));
    for (i, &name) in member_names[..count].iter().enumerate() {
        let m = &member_ints[i * PLEDGE_MEMBER_INT_STRIDE..(i + 1) * PLEDGE_MEMBER_INT_STRIDE];
        w.write_s(name)
            .write_d(m[0]) // level
            .write_d(m[1]) // class_id
            .write_d(0)
            .write_d(1)
            .write_d(m[2]); // online_object_id
    }
    w.finish(true)
}

/// Encodes `QuestList` (`0x80`, C4 protocol 656 `chbhb`: quest rows `dd`, trailing quest-item count `h`).
/// `entries`: flat `[quest_id, condition, ...]`.
pub fn encode_quest_list(entries: &[i32]) -> Vec<u8> {
    let chunks = entries.as_chunks::<2>().0;
    let count = chunks.len().min(i16::MAX as usize);
    let mut w = PacketWriter::with_capacity(0x80, 16 + count * 8);
    w.write_h(count as i16);
    for pair in &chunks[..count] {
        w.write_d(pair[0]).write_d(pair[1]);
    }
    w.write_h_u16(0);
    w.finish(true)
}

pub fn encode_relation_changed(
    actor_id: i32,
    relation: i32,
    auto_attackable: i32,
    karma: i32,
    pvp_flag: i32,
) -> Vec<u8> {
    encode_five_d(0xce, actor_id, relation, auto_attackable, karma, pvp_flag)
}

/// `entries`: flat `[kind, slot, id, level, unknown, ...]`.
pub fn encode_shortcut_init(entries: &[i32]) -> Vec<u8> {
    let count = entries.len() / 5;
    let mut w = PacketWriter::with_capacity(0x45, 16 + count * 20);
    w.write_d(count as i32);
    for row in entries.as_chunks::<5>().0 {
        w.write_d(row[0]).write_d(row[1]).write_d(row[2]);
        if row[0] == 2 {
            w.write_d(row[3]);
        }
        w.write_d(row[4]);
    }
    w.finish(true)
}

/// `entries`: flat `[passive, level, self_id, ...]`.
pub fn encode_skills_list(entries: &[i32]) -> Vec<u8> {
    let count = entries.len() / 3;
    let mut w = PacketWriter::with_capacity(0x58, 16 + count * 12);
    w.write_d(i32::try_from(count).unwrap_or(i32::MAX));
    for triple in entries.as_chunks::<3>().0 {
        w.write_d(triple[0]).write_d(triple[1]).write_d(triple[2]);
    }
    w.finish(true)
}

/// C4 Protocol 656 `AquireSkillList` (`0x8a`).
/// `entries`: `(skill_id, next_level, max_level, sp_cost, requirements_flag)`.
pub fn encode_acquire_skill_list(
    skill_type: i32,
    entries: &[(i32, i32, i32, i32, i32)],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x8a, 16 + entries.len() * 20);
    w.write_d(skill_type);
    w.write_d(i32::try_from(entries.len()).unwrap_or(i32::MAX));
    for &(id, next_level, max_level, sp_cost, requirements) in entries {
        w.write_d(id)
            .write_d(next_level)
            .write_d(max_level)
            .write_d(sp_cost)
            .write_d(requirements);
    }
    w.finish(true)
}

/// C4 Protocol 656 `AquireSkillInfo` (`0x8b`).
/// `reqs`: `(req_type, item_id, count, unk)`.
pub fn encode_acquire_skill_info(
    skill_id: i32,
    level: i32,
    sp_cost: i32,
    mode: i32,
    reqs: &[(i32, i32, i32, i32)],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x8b, 24 + reqs.len() * 16);
    w.write_d(skill_id)
        .write_d(level)
        .write_d(sp_cost)
        .write_d(mode)
        .write_d(i32::try_from(reqs.len()).unwrap_or(i32::MAX));
    for &(req_type, item_id, count, unk) in reqs {
        w.write_d(req_type)
            .write_d(item_id)
            .write_d(count)
            .write_d(unk);
    }
    w.finish(true)
}

/// C4 Protocol 656 `AskJoinFriend` (`0x7d`, `cS`): requestor name.
pub fn encode_friend_recv_request(requestor_name: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x7d, 16 + requestor_name.len() * 2);
    w.write_s(requestor_name);
    w.finish(true)
}

/// C4 Protocol 656 `FriendList` (0xfa): `count (D)` followed by
/// `(friend_id (D), name (S), online (D), object_id (D))` rows.
pub fn encode_friend_list(entries: &[(i32, &str, bool, i32)]) -> Vec<u8> {
    let count = entries.len().min(i32::MAX as usize);
    let mut w = PacketWriter::with_capacity(0xfa, 16 + count * 32);
    w.write_d(count as i32);
    for &(id, name, online, object_id) in &entries[..count] {
        w.write_d(id)
            .write_s(name)
            .write_d(i32::from(online))
            .write_d(object_id);
    }
    w.finish(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketReader;

    #[test]
    fn social_packets_roundtrip_key_fields() {
        let ab = encode_abnormal_status_update(&[1204, 2, 1200, 1068, 3, 600]);
        let mut r = PacketReader::new(&ab);
        assert_eq!(r.opcode(), Some(0x7f));
        assert_eq!(r.read_h().unwrap(), 2);
        assert_eq!(r.read_d().unwrap(), 1204);
        assert_eq!(r.read_h().unwrap(), 2);
        assert_eq!(r.read_d().unwrap(), 1200);

        let sc = encode_shortcut_init(&[2, 0, 1204, 2, 1, 1, 1, 5000, 0, 1]);
        let mut sr = PacketReader::new(&sc);
        assert_eq!(sr.opcode(), Some(0x45));
        assert_eq!(sr.read_d().unwrap(), 2);
        assert_eq!(sr.read_d().unwrap(), 2);
        assert_eq!(sr.read_d().unwrap(), 0);
        assert_eq!(sr.read_d().unwrap(), 1204);
        assert_eq!(sr.read_d().unwrap(), 2);
        assert_eq!(sr.read_d().unwrap(), 1);
        assert_eq!(sr.read_d().unwrap(), 1);
        assert_eq!(sr.read_d().unwrap(), 1);
        assert_eq!(sr.read_d().unwrap(), 5000);
        assert_eq!(sr.read_d().unwrap(), 1);

        let html = encode_npc_html(42, "<html><body>Hi</body></html>");
        let mut hr = PacketReader::new(&html);
        assert_eq!(hr.opcode(), Some(0x0f));
        assert_eq!(hr.read_d().unwrap(), 42);
        assert_eq!(hr.read_s().unwrap(), "<html><body>Hi</body></html>");
        assert_eq!(hr.read_d().unwrap(), 0);
    }

    #[test]
    fn macro_list_and_skills_list_layouts_match_c4_wire() {
        // Empty macro list: leading flag=0, revision (d), count=0, present=0 (`ccdcc`).
        let empty = encode_macro_list(1, 0, None);
        let mut er = PacketReader::new(&empty);
        assert_eq!(er.opcode(), Some(0xe7));
        assert_eq!(er.read_c().unwrap(), 0);
        assert_eq!(er.read_d().unwrap(), 1);
        assert_eq!(er.read_c().unwrap(), 0);
        assert_eq!(er.read_c().unwrap(), 0);
        assert_eq!(empty.len(), 16);
        assert_eq!(er.remaining(), 8);
        assert!(er.read_b(8).unwrap().iter().all(|&b| b == 0));

        // Populated list: commands are re-indexed from 1 in packet order (`ccdccdSSSccb`).
        let commands = [
            MacroCommandEntry { cmd_type: 1, d1: 0, d2: 0, command: "/useskill Self Heal" },
            MacroCommandEntry { cmd_type: 4, d1: 57, d2: 3, command: "/target Bob" },
        ];
        let entry = MacroPacketEntry {
            id: 1000,
            name: "Heal",
            descr: "Self heal",
            acronym: "HL",
            icon: 3,
            commands: &commands,
        };
        let pkt = encode_macro_list(2, 1, Some(&entry));
        let mut r = PacketReader::new(&pkt);
        assert_eq!(r.opcode(), Some(0xe7));
        assert_eq!(r.read_c().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 2);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1000);
        assert_eq!(r.read_s().unwrap(), "Heal");
        assert_eq!(r.read_s().unwrap(), "Self heal");
        assert_eq!(r.read_s().unwrap(), "HL");
        assert_eq!(r.read_c().unwrap(), 3);
        assert_eq!(r.read_c().unwrap(), 2);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_c().unwrap(), 0);
        assert_eq!(r.read_s().unwrap(), "/useskill Self Heal");
        assert_eq!(r.read_c().unwrap(), 2);
        assert_eq!(r.read_c().unwrap(), 4);
        assert_eq!(r.read_d().unwrap(), 57);
        assert_eq!(r.read_c().unwrap(), 3);
        assert_eq!(r.read_s().unwrap(), "/target Bob");

        // Negative control: a different revision/count changes the leading header.
        let other = encode_macro_list(3, 0, None);
        assert_ne!(&pkt[1..6], &other[1..6]);
        // Skills list carries [passive, level, self_id] triples.
        let skills = encode_skills_list(&[1, 1, 3500, 0, 3, 1177]);
        let mut sr = PacketReader::new(&skills);
        assert_eq!(sr.opcode(), Some(0x58));
        assert_eq!(sr.read_d().unwrap(), 2);
        assert_eq!(
            (sr.read_d().unwrap(), sr.read_d().unwrap(), sr.read_d().unwrap()),
            (1, 1, 3500)
        );
        assert_eq!(
            (sr.read_d().unwrap(), sr.read_d().unwrap(), sr.read_d().unwrap()),
            (0, 3, 1177)
        );
    }

    #[test]
    fn party_window_packets_match_c4_layouts() {
        // PartySmallWindowAll: leader id, distribution, count, then member rows
        // (the receiver is excluded by the caller).
        let all = encode_party_small_window_all(
            100,
            3,
            &["Bob"],
            &[101, 10, 20, 30, 40, 50, 60, 7, 5],
        );
        let mut r = PacketReader::new(&all);
        assert_eq!(r.opcode(), Some(0x4e));
        assert_eq!(r.read_d().unwrap(), 100);
        assert_eq!(r.read_d().unwrap(), 3);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 101);
        assert_eq!(r.read_s().unwrap(), "Bob");
        assert_eq!(r.read_d().unwrap(), 10);
        assert_eq!(r.read_d().unwrap(), 20);
        assert_eq!(r.read_d().unwrap(), 30);
        assert_eq!(r.read_d().unwrap(), 40);
        assert_eq!(r.read_d().unwrap(), 50);
        assert_eq!(r.read_d().unwrap(), 60);
        assert_eq!(r.read_d().unwrap(), 7);
        assert_eq!(r.read_d().unwrap(), 5);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 0);

        // PartySmallWindowAdd (0x4f): leader, distribution, then one member row.
        let add = encode_party_small_window_add(100, 3, 101, "Bob", 10, 20, 30, 40, 50, 60, 7, 5);
        let mut ar = PacketReader::new(&add);
        assert_eq!(ar.opcode(), Some(0x4f));
        assert_eq!(ar.read_d().unwrap(), 100);
        assert_eq!(ar.read_d().unwrap(), 3);
        assert_eq!(ar.read_d().unwrap(), 101);
        assert_eq!(ar.read_s().unwrap(), "Bob");
        for expected in [10, 20, 30, 40, 50, 60, 7, 5, 0, 0] {
            assert_eq!(ar.read_d().unwrap(), expected);
        }

        // PartySmallWindowDelete (0x51): object id then name.
        let del = encode_party_small_window_delete(101, "Bob");
        let mut dr = PacketReader::new(&del);
        assert_eq!(dr.opcode(), Some(0x51));
        assert_eq!(dr.read_d().unwrap(), 101);
        assert_eq!(dr.read_s().unwrap(), "Bob");

        // PartySmallWindowUpdate (0x52): id, name, cp/maxCp/hp/maxHp/mp/maxMp/level/class.
        let upd = encode_party_small_window_update(101, "Bob", 10, 20, 30, 40, 50, 60, 7, 5);
        let mut ur = PacketReader::new(&upd);
        assert_eq!(ur.opcode(), Some(0x52));
        assert_eq!(ur.read_d().unwrap(), 101);
        assert_eq!(ur.read_s().unwrap(), "Bob");
        for expected in [10, 20, 30, 40, 50, 60, 7, 5] {
            assert_eq!(ur.read_d().unwrap(), expected);
        }
    }

    #[test]
    fn friend_packets_match_c4_protocol_656() {
        let req = encode_friend_recv_request("Bob");
        let mut rr = PacketReader::new(&req);
        assert_eq!(rr.opcode(), Some(0x7d));
        assert_eq!(rr.read_s().unwrap(), "Bob");
        // 1 (op) + 8 ("Bob\0" UTF-16LE) = 9 bytes; padded with 4-byte checksum slot to 16 (cSd would be 24).
        assert_eq!(req.len(), 16);
        assert_eq!(rr.remaining(), 7);
        assert!(rr.read_b(7).unwrap().iter().all(|&b| b == 0));

        let empty = encode_friend_list(&[]);
        let mut er = PacketReader::new(&empty);
        assert_eq!(er.opcode(), Some(0xfa));
        assert_eq!(er.read_d().unwrap(), 0);
        assert_eq!(empty.len(), 16);
        assert_eq!(er.remaining(), 11);
        assert!(er.read_b(11).unwrap().iter().all(|&b| b == 0));

        let list = encode_friend_list(&[(10, "Alice", true, 10), (20, "Bob", false, 0)]);
        let mut lr = PacketReader::new(&list);
        assert_eq!(lr.opcode(), Some(0xfa));
        assert_eq!(lr.read_d().unwrap(), 2);
        assert_eq!(lr.read_d().unwrap(), 10);
        assert_eq!(lr.read_s().unwrap(), "Alice");
        assert_eq!(lr.read_d().unwrap(), 1);
        assert_eq!(lr.read_d().unwrap(), 10);
        assert_eq!(lr.read_d().unwrap(), 20);
        assert_eq!(lr.read_s().unwrap(), "Bob");
        assert_eq!(lr.read_d().unwrap(), 0);
        assert_eq!(lr.read_d().unwrap(), 0);
    }

    #[test]
    fn show_board_matches_c4_protocol_656() {
        let hide = encode_show_board(false, "ignored");
        let mut hr = PacketReader::new(&hide);
        assert_eq!(hr.opcode(), Some(0x6e));
        assert_eq!(hr.read_c().unwrap(), 0);
        assert!(hr.remaining() == 6 && hide[2..].iter().all(|&b| b == 0), "8-byte C4 padding");

        let shown = encode_show_board(true, "<html><body>Hello</body></html>");
        let mut sr = PacketReader::new(&shown);
        assert_eq!(sr.opcode(), Some(0x6e));
        assert_eq!(sr.read_c().unwrap(), 1);
        for expected_tab in COMMUNITY_BOARD_TABS {
            assert_eq!(sr.read_s().unwrap(), expected_tab);
        }
        assert_eq!(sr.read_s().unwrap(), "101\x08<html><body>Hello</body></html>");
    }

    #[test]
    fn acquire_skill_packets_match_c4_protocol_656() {
        let list = encode_acquire_skill_list(0, &[(70, 1, 13, 2300, 1), (92, 1, 15, 1500, 0)]);
        let mut r = PacketReader::new(&list);
        assert_eq!(r.opcode(), Some(0x8a));
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 2);
        assert_eq!(r.read_d().unwrap(), 70);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 13);
        assert_eq!(r.read_d().unwrap(), 2300);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 92);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 15);
        assert_eq!(r.read_d().unwrap(), 1500);
        assert_eq!(r.read_d().unwrap(), 0);

        let info = encode_acquire_skill_info(70, 1, 2300, 0, &[(4, 1097, 1, 0)]);
        let mut ir = PacketReader::new(&info);
        assert_eq!(ir.opcode(), Some(0x8b));
        assert_eq!(ir.read_d().unwrap(), 70);
        assert_eq!(ir.read_d().unwrap(), 1);
        assert_eq!(ir.read_d().unwrap(), 2300);
        assert_eq!(ir.read_d().unwrap(), 0);
        assert_eq!(ir.read_d().unwrap(), 1);
        assert_eq!(ir.read_d().unwrap(), 4);
        assert_eq!(ir.read_d().unwrap(), 1097);
        assert_eq!(ir.read_d().unwrap(), 1);
        assert_eq!(ir.read_d().unwrap(), 0);
    }
}
