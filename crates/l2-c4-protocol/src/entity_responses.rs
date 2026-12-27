//! Lineage 2 Chronicle 4 entity, character-select, NPC, and pet/summon response encoders.
//! (`#![forbid(unsafe_code)]`, zero external deps, exact C4 wire layouts.)

use crate::wire::{wire_d_bounded, PacketWriter};

/// Fixed `i32` slot layout for `encode_user_info` (`USER_INFO_INTS_LEN = 94`):
/// `0..=2` x, y, z; `3` boat_id; `4` actor_id; `5..=11` race, sex, class_id, level, exp, str, dex;
/// `12..=18` con, int, wit, men, max_hp, hp, max_mp; `19..=20` mp, sp;
/// `21..=36` paperdoll_ids[0..16]; `37..=52` paperdoll_self_ids[0..16];
/// `53..=62` p_atk, atk_spd, p_def, evasion, accuracy, critical, m_atk, cast_spd, m_def, pvp_flag;
/// `63..=67` karma, run_spd, walk_spd, swim_run, swim_walk;
/// `68..=75` hair, hair_color, face, is_gm, clan_id, crest_id, ally_id, ally_crest_id;
/// `76..=89` relation, mount_type, private_store_type, is_crafter, pk, pvp,
///           abnormal_mask, privileges, rec_remain, eval_score, mount_npc_id, inv_limit,
///           max_cp, cp;
/// `90..=91` enchant_effect, large_crest_id;
/// `92..=93` is_noble, is_hero.
pub const USER_INFO_INTS_LEN: usize = 94;
/// Fixed `f64` slot layout for `encode_user_info`:
/// `[total_load, max_load, move_mult, atk_spd_mult, radius, size]`.
pub const USER_INFO_F64S_LEN: usize = 6;

pub fn encode_user_info(
    ints: &[i32; USER_INFO_INTS_LEN],
    f64s: &[f64; USER_INFO_F64S_LEN],
    name: &str,
    title: &str,
    cubics: &[i16],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0x04,
        420 + (name.len() + title.len()) * 2 + cubics.len() * 2,
    );
    w.write_d(ints[0]) // x
        .write_d(ints[1]) // y
        .write_d(ints[2]) // z
        .write_d(ints[3]) // boat_id
        .write_d(ints[4]) // actor_id
        .write_s(name)
        .write_d(ints[5]) // race
        .write_d(ints[6]) // sex
        .write_d(ints[7]) // class_id
        .write_d(ints[8]) // level
        .write_d(ints[9]) // exp
        .write_d(ints[10]) // STR
        .write_d(ints[11]) // DEX
        .write_d(ints[12]) // CON
        .write_d(ints[13]) // INT
        .write_d(ints[14]) // WIT
        .write_d(ints[15]) // MEN
        .write_d(ints[16]) // max_hp
        .write_d(ints[17]) // hp
        .write_d(ints[18]) // max_mp
        .write_d(ints[19]) // mp
        .write_d(ints[20]) // sp
        .write_d_u32(wire_d_bounded(f64s[0])) // total_load
        .write_d_u32(wire_d_bounded(f64s[1])) // max_load
        .write_d(0x28);

    for &pid in &ints[21..37] {
        w.write_d(pid);
    }
    for &psid in &ints[37..53] {
        w.write_d(psid);
    }

    let run = ints[64];
    let walk = ints[65];
    let swim_run = ints[66];
    let swim_walk = ints[67];
    w.write_d(ints[53]) // p_atk
        .write_d(ints[54]) // atk_spd
        .write_d(ints[55]) // p_def
        .write_d(ints[56]) // evasion
        .write_d(ints[57]) // accuracy
        .write_d(ints[58]) // critical
        .write_d(ints[59]) // m_atk
        .write_d(ints[60]) // cast_spd
        .write_d(ints[54]) // atk_spd (repeated in C4)
        .write_d(ints[61]) // m_def
        .write_d(ints[62]) // pvp_flag
        .write_d(ints[63]) // karma
        .write_d(run)
        .write_d(walk)
        .write_d(swim_run)
        .write_d(swim_walk)
        .write_d(run) // floating run
        .write_d(walk) // floating walk
        .write_d(run) // flying run
        .write_d(walk) // flying walk
        .write_f(f64s[2]) // move_mult
        .write_f(f64s[3]) // atk_spd_mult
        .write_f(f64s[4]) // radius
        .write_f(f64s[5]) // size
        .write_d(ints[68]) // hair
        .write_d(ints[69]) // hair_color
        .write_d(ints[70]) // face
        .write_d(ints[71]) // is_gm
        .write_s(title)
        .write_d(ints[72]) // clan_id
        .write_d(ints[73]) // crest_id
        .write_d(ints[74]) // ally_id
        .write_d(ints[75]) // ally_crest_id
        .write_d(ints[76]) // relation
        .write_c((ints[77] & 0xff) as u8) // mount_type
        .write_c((ints[78] & 0xff) as u8) // private_store_type
        .write_c((ints[79] & 0xff) as u8) // is_crafter
        .write_d(ints[80]) // pk
        .write_d(ints[81]) // pvp
        .write_h(cubics.len().min(i16::MAX as usize) as i16);

    for &cubic_id in cubics.iter().take(i16::MAX as usize) {
        w.write_h(cubic_id);
    }

    w.write_c(0x00) // party matching
        .write_d(ints[82]) // abnormal_mask
        .write_c(0x00)
        .write_d(ints[83]) // clan privileges
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_h(i16::try_from(ints[84].clamp(0, i32::from(i16::MAX))).unwrap_or(0)) // rec_remain
        .write_h(i16::try_from(ints[85].clamp(0, i32::from(i16::MAX))).unwrap_or(0)) // eval_score
        .write_d(1_000_000i32.wrapping_add(ints[86])) // mount_npc_id
        .write_h(i16::try_from(ints[87].clamp(0, i32::from(i16::MAX))).unwrap_or(0)) // inventory_limit
        .write_d(ints[7]) // class_id
        .write_d(0)
        .write_d(ints[88]) // max_cp
        .write_d(ints[89]) // cp
        .write_c((ints[90] & 0xff) as u8) // enchant_effect
        .write_c(0x00) // team circle
        .write_d(ints[91]) // large_crest_id
        .write_c((ints[92] & 0xff) as u8) // noble
        .write_c((ints[93] & 0xff) as u8) // hero
        .write_c(0x00) // fishing
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0x00ff_ffff); // name color
    w.finish(true)
}

/// Fixed `i32` slot layout for `encode_char_info` (`CHAR_INFO_INTS_LEN = 44`):
/// `0..=4` x, y, z, boat_id, actor_id; `5..=7` race, sex, class_id;
/// `8..=15` head, weapon, shield, hands, chest, pants, feet, hair_slot;
/// `16..=19` pvp_flag, karma, cast_spd, atk_spd;
/// `20..=23` run, walk, swim_run, swim_walk;
/// `24..=26` hair, hair_color, face;
/// `27..=30` clan_id, crest_id, ally_id, ally_crest_id;
/// `31..=35` standing, running, dead, mount_type, private_store_type;
/// `36..=41` abnormal_mask, swimming, eval_score, mount_npc_id, enchant_effect, large_crest_id;
/// `42..=43` is_noble, is_hero.
pub const CHAR_INFO_INTS_LEN: usize = 44;
/// Fixed `f64` slot layout for `encode_char_info`: `[move_mult, atk_spd_mult, radius, size]`.
pub const CHAR_INFO_F64S_LEN: usize = 4;

pub fn encode_char_info(
    ints: &[i32; CHAR_INFO_INTS_LEN],
    f64s: &[f64; CHAR_INFO_F64S_LEN],
    name: &str,
    title: &str,
    cubics: &[i16],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0x03,
        280 + (name.len() + title.len()) * 2 + cubics.len() * 2,
    );
    let weapon = ints[9];
    let pvp_flag = ints[16];
    let karma = ints[17];
    let run = ints[20];
    let walk = ints[21];
    let swim_run = ints[22];
    let swim_walk = ints[23];

    w.write_d(ints[0]) // x
        .write_d(ints[1]) // y
        .write_d(ints[2]) // z
        .write_d(ints[3]) // boat_id
        .write_d(ints[4]) // actor_id
        .write_s(name)
        .write_d(ints[5]) // race
        .write_d(ints[6]) // sex
        .write_d(ints[7]) // class_id
        .write_d(0) // hair all
        .write_d(ints[8]) // head
        .write_d(weapon) // weapon
        .write_d(ints[10]) // shield
        .write_d(ints[11]) // hands
        .write_d(ints[12]) // chest
        .write_d(ints[13]) // pants
        .write_d(ints[14]) // feet
        .write_d(0) // back
        .write_d(weapon) // two-hand weapon display
        .write_d(ints[15]) // hair slot
        .write_d(pvp_flag)
        .write_d(karma)
        .write_d(ints[18]) // cast_spd
        .write_d(ints[19]) // atk_spd
        .write_d(pvp_flag)
        .write_d(karma)
        .write_d(run)
        .write_d(walk)
        .write_d(swim_run)
        .write_d(swim_walk)
        .write_d(run)
        .write_d(walk)
        .write_d(run)
        .write_d(walk)
        .write_f(f64s[0]) // move_mult
        .write_f(f64s[1]) // atk_spd_mult
        .write_f(f64s[2]) // radius
        .write_f(f64s[3]) // size
        .write_d(ints[24]) // hair
        .write_d(ints[25]) // hair_color
        .write_d(ints[26]) // face
        .write_s(title)
        .write_d(ints[27]) // clan_id
        .write_d(ints[28]) // crest_id
        .write_d(ints[29]) // ally_id
        .write_d(ints[30]) // ally_crest_id
        .write_d(0)
        .write_c((ints[31] & 0xff) as u8) // standing
        .write_c((ints[32] & 0xff) as u8) // running
        .write_c(0x00) // combat (intentionally 0 in C4)
        .write_c((ints[33] & 0xff) as u8) // dead
        .write_c(0x00) // invisible
        .write_c((ints[34] & 0xff) as u8) // mount_type
        .write_c((ints[35] & 0xff) as u8) // private_store_type
        .write_h(cubics.len().min(i16::MAX as usize) as i16);

    for &cubic_id in cubics.iter().take(i16::MAX as usize) {
        w.write_h(cubic_id);
    }

    w.write_c(0x00) // party matching
        .write_d(ints[36]) // abnormal_mask
        .write_c((ints[37] & 0xff) as u8) // swimming
        .write_h(i16::try_from(ints[38].clamp(0, i32::from(i16::MAX))).unwrap_or(0)) // eval_score
        .write_d(1_000_000i32.wrapping_add(ints[39])) // mount_npc_id
        .write_d(ints[7]) // class_id
        .write_d(0)
        .write_c((ints[40] & 0xff) as u8) // enchant_effect
        .write_c(0x00) // team circle
        .write_d(ints[41]) // large_crest_id
        .write_c((ints[42] & 0xff) as u8) // noble
        .write_c((ints[43] & 0xff) as u8) // hero
        .write_c(0x00) // fishing
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0x00ff_ffff);
    w.finish(true)
}

/// Fixed `i32` slot layout for `encode_npc_info` (`NPC_INFO_INTS_LEN = 19`):
/// `0..=6` id, disp_self_id, attackable, x, y, z, head;
/// `7..=10` cast_spd, atk_spd, run_spd, walk_spd;
/// `11..=13` weapon, armor, shield;
/// `14..=17` state_run, state_attack, dead_state, state_invisible;
/// `18` abnormal_mask.
pub const NPC_INFO_INTS_LEN: usize = 19;
/// Fixed `f64` slot layout for `encode_npc_info`: `[atk_spd_mult, radius, size, move_spd_mult]`.
pub const NPC_INFO_F64S_LEN: usize = 4;

pub fn encode_npc_info(
    ints: &[i32; NPC_INFO_INTS_LEN],
    f64s: &[f64; NPC_INFO_F64S_LEN],
    name: &str,
    title: &str,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x16, 224 + (name.len() + title.len()) * 2);
    let run = ints[9];
    let walk = ints[10];
    w.write_d(ints[0]) // id
        .write_d(ints[1]) // disp_self_id
        .write_d(ints[2]) // attackable
        .write_d(ints[3]) // x
        .write_d(ints[4]) // y
        .write_d(ints[5]) // z
        .write_d(ints[6]) // head
        .write_d(0)
        .write_d(ints[7]) // cast_spd
        .write_d(ints[8]) // atk_spd
        .write_d(run)
        .write_d(walk)
        .write_d(run)
        .write_d(walk)
        .write_d(run)
        .write_d(walk)
        .write_d(run)
        .write_d(walk)
        .write_f(f64s[3]) // move multiplier
        .write_f(f64s[0]) // atk_spd_mult
        .write_f(f64s[1]) // radius
        .write_f(f64s[2]) // size
        .write_d(ints[11]) // weapon
        .write_d(ints[12]) // armor
        .write_d(ints[13]) // shield
        .write_c(0x01) // name above character
        .write_c((ints[14] & 0xff) as u8) // state_run
        .write_c((ints[15] & 0xff) as u8) // state_attack
        .write_c((ints[16] & 0xff) as u8) // dead_state
        .write_c((ints[17] & 0xff) as u8) // state_invisible
        .write_s(name)
        .write_s(title)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(ints[18]) // abnormal_mask
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_c(0)
        .write_c(0)
        .write_f(f64s[1]) // radius
        .write_f(f64s[2]) // size
        .write_d(0);
    w.finish(true)
}

/// Fixed `i32` slot layout for `encode_pet_info` (`PET_INFO_INTS_LEN = 39`):
/// `0..=6` summon_type, id, npc_self_id, x, y, z, head;
/// `7..=10` cast_spd, atk_spd, run_spd, walk_spd;
/// `11..=15` has_owner, state_run, in_combat, is_dead, val;
/// `16..=25` owner_pvp_flag, owner_karma, current_fed, max_fed, hp, max_hp, mp, max_mp, sp, level;
/// `26..=32` exp, exp_this, exp_next, load, max_load, p_atk, p_def;
/// `33..=38` m_atk, m_def, acc, eva, crit, rideable.
pub const PET_INFO_INTS_LEN: usize = 39;

pub fn encode_pet_info(
    ints: &[i32; PET_INFO_INTS_LEN],
    radius: f64,
    size: f64,
    name: &str,
    title: &str,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xb1, 256 + (name.len() + title.len()) * 2);
    let cast_spd = ints[7];
    let atk_spd = ints[8];
    let run = ints[9];
    let walk = ints[10];
    w.write_d(ints[0]) // summon_type (2 pet, 1 summon)
        .write_d(ints[1]) // id
        .write_d(ints[2].wrapping_add(1_000_000)) // template_id + 1000000
        .write_d(0)
        .write_d(ints[3]) // x
        .write_d(ints[4]) // y
        .write_d(ints[5]) // z
        .write_d(ints[6]) // head
        .write_d(0)
        .write_d(cast_spd)
        .write_d(atk_spd)
        .write_d(run)
        .write_d(walk)
        .write_d(run)
        .write_d(walk)
        .write_d(run)
        .write_d(walk)
        .write_d(run)
        .write_d(walk)
        .write_f(1.0)
        .write_f(1.0)
        .write_f(radius)
        .write_f(size)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_c((ints[11] & 0xff) as u8) // has_owner
        .write_c((ints[12] & 0xff) as u8) // state_run
        .write_c((ints[13] & 0xff) as u8) // in_combat
        .write_c((ints[14] & 0xff) as u8) // is_dead
        .write_c((ints[15] & 0xff) as u8) // val
        .write_s(name)
        .write_s(title)
        .write_d(1)
        .write_d(ints[16]) // owner_pvp_flag
        .write_d(ints[17]) // owner_karma
        .write_d(ints[18]) // current_fed
        .write_d(ints[19]) // max_fed
        .write_d(ints[20]) // hp
        .write_d(ints[21]) // max_hp
        .write_d(ints[22]) // mp
        .write_d(ints[23]) // max_mp
        .write_d(ints[24]) // sp
        .write_d(ints[25]) // level
        .write_d(ints[26]) // exp
        .write_d(ints[27]) // exp_this
        .write_d(ints[28]) // exp_next
        .write_d(ints[29]) // load
        .write_d(ints[30]) // max_load
        .write_d(ints[31]) // p_atk
        .write_d(ints[32]) // p_def
        .write_d(ints[33]) // m_atk
        .write_d(ints[34]) // m_def
        .write_d(ints[35]) // acc
        .write_d(ints[36]) // eva
        .write_d(ints[37]) // crit
        .write_d(run)
        .write_d(atk_spd)
        .write_d(cast_spd)
        .write_d(0)
        .write_h(i16::try_from(ints[38].clamp(0, i32::from(i16::MAX))).unwrap_or(0)) // rideable
        .write_c(0)
        .write_h(0)
        .write_c(0)
        .write_d(0)
        .write_d(0);
    w.finish(true)
}

/// Fixed `i32` slot layout for `encode_pet_status_update` (`PET_STATUS_UPDATE_INTS_LEN = 15`):
/// `[summon_type, id, x, y, z, current_fed, max_fed, hp, max_hp, mp, max_mp, level, exp, exp_this, exp_next]`.
pub const PET_STATUS_UPDATE_INTS_LEN: usize = 15;

pub fn encode_pet_status_update(ints: &[i32; PET_STATUS_UPDATE_INTS_LEN]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xb5, 80);
    w.write_d(ints[0])
        .write_d(ints[1])
        .write_d(ints[2])
        .write_d(ints[3])
        .write_d(ints[4])
        .write_s("")
        .write_d(ints[5])
        .write_d(ints[6])
        .write_d(ints[7])
        .write_d(ints[8])
        .write_d(ints[9])
        .write_d(ints[10])
        .write_d(ints[11])
        .write_d(ints[12])
        .write_d(ints[13])
        .write_d(ints[14]);
    w.finish(true)
}

/// Per-character stride in `ints` for `encode_char_select_info` (`CHAR_SELECT_INT_STRIDE = 47`):
/// `0..=10` id, sex, race, class_id, loc_x, loc_y, loc_z, sp, exp, level, karma;
/// `11..=26` paperdoll_ids[0..16] (slots 0..14, weapon_id, 0);
/// `27..=42` paperdoll_self_ids[0..16] (slots 0..14, weapon_self_id, 0);
/// `43..=46` hair, hair_color, face, enchant_effect.
pub const CHAR_SELECT_INT_STRIDE: usize = 47;
/// Per-character stride in `f64s`: `[hp, mp, max_hp, max_mp]`.
pub const CHAR_SELECT_F64_STRIDE: usize = 4;

pub fn encode_char_select_info(
    names: &[&str],
    usernames: &[&str],
    ints: &[i32],
    f64s: &[f64],
) -> Vec<u8> {
    let count = names
        .len()
        .min(usernames.len())
        .min(ints.len() / CHAR_SELECT_INT_STRIDE)
        .min(f64s.len() / CHAR_SELECT_F64_STRIDE);
    let mut w = PacketWriter::with_capacity(0x13, 16 + count * 300);
    w.write_d(count as i32);
    for i in 0..count {
        let bi = i * CHAR_SELECT_INT_STRIDE;
        let bf = i * CHAR_SELECT_F64_STRIDE;
        let c = &ints[bi..bi + CHAR_SELECT_INT_STRIDE];
        let f = &f64s[bf..bf + CHAR_SELECT_F64_STRIDE];
        w.write_s(names[i])
            .write_d(c[0]) // id
            .write_s(usernames[i])
            .write_d(0x5555_5555)
            .write_d(0)
            .write_d(0)
            .write_d(c[1]) // sex
            .write_d(c[2]) // race
            .write_d(c[3]) // class_id
            .write_d(1)
            .write_d(c[4]) // loc_x
            .write_d(c[5]) // loc_y
            .write_d(c[6]) // loc_z
            .write_f(f[0]) // hp
            .write_f(f[1]) // mp
            .write_d(c[7]) // sp
            .write_d(c[8]) // exp
            .write_d(c[9]) // level
            .write_d(c[10]); // karma
        for _ in 0..9 {
            w.write_d(0);
        }
        for &pid in &c[11..27] {
            w.write_d(pid);
        }
        for &psid in &c[27..43] {
            w.write_d(psid);
        }
        w.write_d(c[43]) // hair
            .write_d(c[44]) // hair_color
            .write_d(c[45]) // face
            .write_f(f[2]) // max_hp
            .write_f(f[3]) // max_mp
            .write_d(0) // delete timer
            .write_d(c[3]) // class_id
            .write_d(0) // active slot
            .write_c((c[46] & 0xff) as u8); // enchant effect
    }
    w.finish(true)
}

/// Fixed `i32` slot layout for `encode_char_selected` (`CHAR_SELECTED_INTS_LEN = 21`):
/// `[id, clan_id, sex, race, class_id, is_active, loc_x, loc_y, loc_z, sp, exp, level,
///   karma, pk, int_, str_, con, men, dex, wit, game_minute]`.
pub const CHAR_SELECTED_INTS_LEN: usize = 21;

pub fn encode_char_selected(
    ints: &[i32; CHAR_SELECTED_INTS_LEN],
    hp: f64,
    mp: f64,
    name: &str,
    title: &str,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x15, 320 + (name.len() + title.len()) * 2);
    w.write_s(name)
        .write_d(ints[0]) // id
        .write_s(title)
        .write_d(0x5555_5555)
        .write_d(ints[1]) // clan_id
        .write_d(0)
        .write_d(ints[2]) // sex
        .write_d(ints[3]) // race
        .write_d(ints[4]) // class_id
        .write_d(ints[5]) // is_active
        .write_d(ints[6]) // loc_x
        .write_d(ints[7]) // loc_y
        .write_d(ints[8]) // loc_z
        .write_f(hp)
        .write_f(mp)
        .write_d(ints[9]) // sp
        .write_d(ints[10]) // exp
        .write_d(ints[11]) // level
        .write_d(ints[12]) // karma
        .write_d(ints[13]) // pk
        .write_d(ints[14]) // INT
        .write_d(ints[15]) // STR
        .write_d(ints[16]) // CON
        .write_d(ints[17]) // MEN
        .write_d(ints[18]) // DEX
        .write_d(ints[19]); // WIT
    for _ in 0..32 {
        w.write_d(0);
    }
    w.write_d(ints[20]) // game_minute
        .write_d(0)
        .write_d(ints[4]); // class_id
    for _ in 0..12 {
        w.write_d(0);
    }
    w.finish(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketReader;

    #[test]
    fn entity_encoders_roundtrip_headers_and_fields() {
        let mut ui = [0i32; USER_INFO_INTS_LEN];
        ui[0] = 100;
        ui[1] = -200;
        ui[2] = -3000;
        ui[4] = 2_000_001;
        ui[7] = 10;
        ui[8] = 40;
        let uf = [500.0, 5000.0, 1.0, 1.0, 8.0, 24.0];
        let ubuf = encode_user_info(&ui, &uf, "Hero", "Title", &[1, 2]);
        let mut ur = PacketReader::new(&ubuf);
        assert_eq!(ur.opcode(), Some(0x04));
        assert_eq!(ur.read_d().unwrap(), 100);
        assert_eq!(ur.read_d().unwrap(), -200);
        assert_eq!(ur.read_d().unwrap(), -3000);
        assert_eq!(ur.read_d().unwrap(), 0);
        assert_eq!(ur.read_d().unwrap(), 2_000_001);
        assert_eq!(ur.read_s().unwrap(), "Hero");

        let mut ci = [0i32; CHAR_INFO_INTS_LEN];
        ci[4] = 2_000_002;
        let cbuf = encode_char_info(&ci, &[1.0, 1.0, 8.0, 24.0], "Other", "Shop", &[]);
        let mut cr = PacketReader::new(&cbuf);
        assert_eq!(cr.opcode(), Some(0x03));
        assert_eq!(cr.read_d().unwrap(), 0);
        assert_eq!(cr.read_d().unwrap(), 0);
        assert_eq!(cr.read_d().unwrap(), 0);
        assert_eq!(cr.read_d().unwrap(), 0);
        assert_eq!(cr.read_d().unwrap(), 2_000_002);
        assert_eq!(cr.read_s().unwrap(), "Other");

        // Verify noble/hero aura flag bytes precede fishing(1) + 3*d(12) + name_color(0x00ff_ffff).
        let read_noble_hero = |pkt: &[u8]| -> (u8, u8, u8) {
            let marker = 0x00ff_ffffu32.to_le_bytes();
            let pos = pkt
                .windows(4)
                .rposition(|w| w == marker)
                .expect("name_color marker 0x00ffffff");
            (pkt[pos - 15], pkt[pos - 14], pkt[pos - 13])
        };
        let mut ui_h = [0i32; USER_INFO_INTS_LEN];
        ui_h[92] = 1;
        ui_h[93] = 1;
        let ubuf_h = encode_user_info(&ui_h, &uf, "Hero", "Title", &[]);
        assert_eq!(read_noble_hero(&ubuf_h), (1, 1, 0), "UserInfo noble/hero/fishing");
        let ubuf_0 = encode_user_info(&ui, &uf, "Hero", "Title", &[]);
        assert_eq!(read_noble_hero(&ubuf_0), (0, 0, 0), "UserInfo zero control");

        let mut ci_h = [0i32; CHAR_INFO_INTS_LEN];
        ci_h[42] = 1;
        ci_h[43] = 1;
        let cbuf_h = encode_char_info(&ci_h, &[1.0, 1.0, 8.0, 24.0], "Other", "Shop", &[]);
        assert_eq!(read_noble_hero(&cbuf_h), (1, 1, 0), "CharInfo noble/hero/fishing");
        let cbuf_0 = encode_char_info(&ci, &[1.0, 1.0, 8.0, 24.0], "Other", "Shop", &[]);
        assert_eq!(read_noble_hero(&cbuf_0), (0, 0, 0), "CharInfo zero control");

        let mut ni = [0i32; NPC_INFO_INTS_LEN];
        ni[0] = 3_000_001;
        ni[1] = 1_007_001;
        let nbuf = encode_npc_info(&ni, &[1.0, 8.0, 24.0, 1.0], "Guard", "Town");
        let mut nr = PacketReader::new(&nbuf);
        assert_eq!(nr.opcode(), Some(0x16));
        assert_eq!(nr.read_d().unwrap(), 3_000_001);
        assert_eq!(nr.read_d().unwrap(), 1_007_001);

        let mut pi = [0i32; PET_INFO_INTS_LEN];
        pi[0] = 1;
        pi[1] = 4_000_001;
        pi[2] = 12_006;
        let pbuf = encode_pet_info(&pi, 8.0, 24.0, "Wolf", "");
        let mut pr = PacketReader::new(&pbuf);
        assert_eq!(pr.opcode(), Some(0xb1));
        assert_eq!(pr.read_d().unwrap(), 1);
        assert_eq!(pr.read_d().unwrap(), 4_000_001);
        assert_eq!(pr.read_d().unwrap(), 1_012_006);

        let cs = encode_char_selected(&[7; CHAR_SELECTED_INTS_LEN], 150.0, 80.0, "Hero", "T");
        let mut csr = PacketReader::new(&cs);
        assert_eq!(csr.opcode(), Some(0x15));
        assert_eq!(csr.read_s().unwrap(), "Hero");
        assert_eq!(csr.read_d().unwrap(), 7);
        assert_eq!(csr.read_s().unwrap(), "T");
        assert_eq!(csr.read_d().unwrap(), 0x5555_5555);
    }
}
