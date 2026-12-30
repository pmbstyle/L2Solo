#![forbid(unsafe_code)]

//! Deterministic byte-level Lineage 2 Chronicle 4 (protocol 656) framing and layout audit tests.
//! Every encoder under audit is decoded field-by-field from raw wire bytes with strict trailing
//! zero-padding assertions plus positive and negative boundary controls.

use l2_c4_protocol::crypto::C4XorCipher;
use l2_c4_protocol::door_packets::{encode_door_info, encode_door_status_update};
use l2_c4_protocol::economy_responses::{
    encode_items_list, encode_multi_sell_list_with_enchants, encode_package_sendable_list,
    encode_package_to_list, encode_pet_item_list, encode_private_store_list_buy,
    encode_private_store_list_sell, encode_private_store_manage_list_buy,
    encode_private_store_manage_list_sell, encode_purchase_list, encode_sell_list,
    encode_ware_house_deposit_list, encode_ware_house_withdrawal_list,
};
use l2_c4_protocol::entity_responses::{
    encode_char_info, encode_npc_info, encode_pet_info, encode_pet_status_update, encode_user_info,
    CHAR_INFO_INTS_LEN, NPC_INFO_INTS_LEN, PET_INFO_INTS_LEN, PET_STATUS_UPDATE_INTS_LEN,
    USER_INFO_INTS_LEN,
};
use l2_c4_protocol::framing::{frame_packet, unframe_body, TcpStreamFramer};
use l2_c4_protocol::game_requests::{decode_game_request, GameRequest, RequestDecodeError};
use l2_c4_protocol::game_responses::{
    encode_attack, encode_auto_soul_shot, encode_die, encode_ex_fishing_end,
    encode_ex_fishing_hp_regen, encode_ex_fishing_start, encode_ex_fishing_start_combat,
    encode_ex_olympiad_match_end, encode_ex_olympiad_mode, encode_ex_olympiad_spelled_info,
    encode_ex_olympiad_user_info, encode_ex_storage_max_count, encode_magic_skill_canceld,
    encode_magic_skill_launched, encode_party_member_position,
    encode_party_small_window_delete_all, encode_pledge_show_member_list_delete,
    encode_pledge_show_member_list_delete_all, encode_revive, encode_skill_started,
    encode_status_update, AttackHit,
};
use l2_c4_protocol::manor_packets::{
    encode_ex_show_crop_setting, encode_ex_show_seed_setting, CropSettingEntry, SeedSettingEntry,
};
use l2_c4_protocol::olympiad;
use l2_c4_protocol::social_responses::{
    encode_abnormal_status_update, encode_party_small_window_add, encode_party_small_window_all,
    encode_party_small_window_delete, encode_party_small_window_update, encode_party_spelled,
    encode_pledge_show_info_update, encode_pledge_show_member_list_add,
    encode_pledge_show_member_list_all, encode_pledge_show_member_list_update, encode_quest_list,
    encode_skills_list, PLEDGE_ALL_HEADER_INTS,
};
use l2_c4_protocol::wire::{PacketReader, PacketWriter, WireError};

fn assert_checksum_padding(buf: &[u8], r: &PacketReader<'_>) {
    assert_eq!(
        buf.len() % 8,
        0,
        "SendPacket::finish(true) length must be an 8-byte multiple, got {}",
        buf.len()
    );
    let rem = r.remaining();
    assert!(
        (4..=11).contains(&rem),
        "expected 4..=11 trailing checksum/padding bytes, got {rem} (total={})",
        buf.len()
    );
    assert!(
        buf[buf.len() - rem..].iter().all(|&b| b == 0),
        "trailing padding bytes must be zero"
    );
}

fn read_u16_le(r: &mut PacketReader<'_>) -> u16 {
    u16::from_le_bytes(r.read_h().unwrap().to_le_bytes())
}

fn read_u32_le(r: &mut PacketReader<'_>) -> u32 {
    u32::from_le_bytes(r.read_d().unwrap().to_le_bytes())
}

#[test]
fn quest_list_0x80_exact_c4_656_chbhb_layout() {
    for entries in [&[][..], &[258, 1][..], &[258, 1, 231, 2][..]] {
        let buf = encode_quest_list(entries);
        let mut r = PacketReader::new(&buf);
        assert_eq!(buf[0], 0x80);
        let quest_count = read_u16_le(&mut r);
        assert_eq!(quest_count as usize, entries.len() / 2);
        for pair in entries.as_chunks::<2>().0 {
            assert_eq!(r.read_d().unwrap(), pair[0]);
            assert_eq!(r.read_d().unwrap(), pair[1]);
        }
        // Trailing quest-item count must be encoded inside the payload before finish(true) padding.
        assert_eq!(read_u16_le(&mut r), 0);
        assert_checksum_padding(&buf, &r);
    }
}

#[test]
fn user_info_0x04_exact_c4_656_layout_and_i16_clamps() {
    let mut ints = [0i32; USER_INFO_INTS_LEN];
    for (i, slot) in ints.iter_mut().enumerate() {
        *slot = (i as i32) + 1;
    }
    ints[0] = -81234;
    ints[1] = 148900;
    ints[2] = -3460;
    ints[4] = 268435456;
    ints[84] = 40_000; // rec_remain overflow -> clamp to i16::MAX
    ints[85] = -5; // eval_score negative -> clamp to 0
    ints[86] = 12_526; // mount_npc_id -> +1_000_000
    ints[87] = 50_000; // inventory_limit overflow -> clamp to i16::MAX
    ints[90] = 7; // enchant_effect
    ints[92] = 1; // noble
    ints[93] = 1; // hero
    let f64s = [1234.0, 50000.0, 1.15, 1.25, 9.0, 23.0];
    let cubics = [1i16, 4i16];

    let buf = encode_user_info(&ints, &f64s, "HeadlessChar1", "C4Title", &cubics);
    let mut r = PacketReader::new(&buf);
    assert_eq!(r.opcode(), Some(0x04));
    assert_eq!(r.read_d().unwrap(), -81234);
    assert_eq!(r.read_d().unwrap(), 148900);
    assert_eq!(r.read_d().unwrap(), -3460);
    assert_eq!(r.read_d().unwrap(), ints[3]);
    assert_eq!(r.read_d().unwrap(), 268435456);
    assert_eq!(r.read_s().unwrap(), "HeadlessChar1");
    for (idx, &val) in ints.iter().enumerate().take(21).skip(5) {
        assert_eq!(r.read_d().unwrap(), val, "UserInfo int[{idx}]");
    }
    assert_eq!(read_u32_le(&mut r), 1234);
    assert_eq!(read_u32_le(&mut r), 50000);
    assert_eq!(r.read_d().unwrap(), 0x28, "C4 weapon equipped marker");
    for (idx, &val) in ints.iter().enumerate().take(37).skip(21) {
        assert_eq!(r.read_d().unwrap(), val, "paperdoll obj[{idx}]");
    }
    for (idx, &val) in ints.iter().enumerate().take(53).skip(37) {
        assert_eq!(r.read_d().unwrap(), val, "paperdoll self_id[{idx}]");
    }
    assert_eq!(r.read_d().unwrap(), ints[53]);
    assert_eq!(r.read_d().unwrap(), ints[54]);
    assert_eq!(r.read_d().unwrap(), ints[55]);
    assert_eq!(r.read_d().unwrap(), ints[56]);
    assert_eq!(r.read_d().unwrap(), ints[57]);
    assert_eq!(r.read_d().unwrap(), ints[58]);
    assert_eq!(r.read_d().unwrap(), ints[59]);
    assert_eq!(r.read_d().unwrap(), ints[60]);
    assert_eq!(r.read_d().unwrap(), ints[54], "C4 repeated atk_spd");
    assert_eq!(r.read_d().unwrap(), ints[61]);
    assert_eq!(r.read_d().unwrap(), ints[62]);
    assert_eq!(r.read_d().unwrap(), ints[63]);
    for expected in [
        ints[64], ints[65], ints[66], ints[67], ints[64], ints[65], ints[64], ints[65],
    ] {
        assert_eq!(r.read_d().unwrap(), expected);
    }
    assert_eq!(r.read_f().unwrap(), 1.15);
    assert_eq!(r.read_f().unwrap(), 1.25);
    assert_eq!(r.read_f().unwrap(), 9.0);
    assert_eq!(r.read_f().unwrap(), 23.0);
    for &val in &ints[68..=71] {
        assert_eq!(r.read_d().unwrap(), val);
    }
    assert_eq!(r.read_s().unwrap(), "C4Title");
    for &val in &ints[72..=76] {
        assert_eq!(r.read_d().unwrap(), val);
    }
    assert_eq!(r.read_c().unwrap(), ints[77] as u8);
    assert_eq!(r.read_c().unwrap(), ints[78] as u8);
    assert_eq!(r.read_c().unwrap(), ints[79] as u8);
    assert_eq!(r.read_d().unwrap(), ints[80]);
    assert_eq!(r.read_d().unwrap(), ints[81]);
    assert_eq!(r.read_h().unwrap(), 2);
    assert_eq!(r.read_h().unwrap(), 1);
    assert_eq!(r.read_h().unwrap(), 4);
    assert_eq!(r.read_c().unwrap(), 0); // party matching
    assert_eq!(r.read_d().unwrap(), ints[82]); // abnormal_mask
    assert_eq!(r.read_c().unwrap(), 0);
    assert_eq!(r.read_d().unwrap(), ints[83]); // clan privileges
    for _ in 0..7 {
        assert_eq!(r.read_d().unwrap(), 0);
    }
    assert_eq!(r.read_h().unwrap(), i16::MAX, "rec_remain clamped");
    assert_eq!(r.read_h().unwrap(), 0, "eval_score negative clamped to 0");
    assert_eq!(r.read_d().unwrap(), 1_012_526, "mount_npc_id + 1_000_000");
    assert_eq!(r.read_h().unwrap(), i16::MAX, "inventory_limit clamped");
    assert_eq!(r.read_d().unwrap(), ints[7]); // class_id
    assert_eq!(r.read_d().unwrap(), 0);
    assert_eq!(r.read_d().unwrap(), ints[88]); // max_cp
    assert_eq!(r.read_d().unwrap(), ints[89]); // cp
    assert_eq!(r.read_c().unwrap(), 7); // enchant
    assert_eq!(r.read_c().unwrap(), 0); // team
    assert_eq!(r.read_d().unwrap(), ints[91]); // large_crest_id
    assert_eq!(r.read_c().unwrap(), 1); // noble
    assert_eq!(r.read_c().unwrap(), 1); // hero
    assert_eq!(r.read_c().unwrap(), 0); // fishing
    assert_eq!(r.read_d().unwrap(), 0);
    assert_eq!(r.read_d().unwrap(), 0);
    assert_eq!(r.read_d().unwrap(), 0);
    assert_eq!(r.read_d().unwrap(), 0x00ff_ffff);
    assert_checksum_padding(&buf, &r);
}

#[test]
fn char_info_0x03_npc_info_0x16_and_pet_info_0xb1_exact_c4_656_layouts() {
    let mut ci = [0i32; CHAR_INFO_INTS_LEN];
    for (i, slot) in ci.iter_mut().enumerate() {
        *slot = (i as i32) + 10;
    }
    ci[38] = 65_000; // eval_score overflow -> clamp to i16::MAX
    ci[39] = 0; // unmounted -> 1_000_000
    ci[40] = 6; // enchant
    ci[42] = 1;
    ci[43] = 0;
    let cbuf = encode_char_info(&ci, &[1.05, 1.1, 8.0, 22.0], "PeerChar", "Shop", &[3]);
    let mut cr = PacketReader::new(&cbuf);
    assert_eq!(cr.opcode(), Some(0x03));
    for &val in &ci[0..=4] {
        assert_eq!(cr.read_d().unwrap(), val);
    }
    assert_eq!(cr.read_s().unwrap(), "PeerChar");
    assert_eq!(cr.read_d().unwrap(), ci[5]);
    assert_eq!(cr.read_d().unwrap(), ci[6]);
    assert_eq!(cr.read_d().unwrap(), ci[7]);
    // 11 paperdoll dwords (no C5/IL HAIR2)
    for expected in [
        0, ci[8], ci[9], ci[10], ci[11], ci[12], ci[13], ci[14], 0, ci[9], ci[15],
    ] {
        assert_eq!(cr.read_d().unwrap(), expected);
    }
    for expected in [ci[16], ci[17], ci[18], ci[19], ci[16], ci[17]] {
        assert_eq!(cr.read_d().unwrap(), expected);
    }
    for expected in [
        ci[20], ci[21], ci[22], ci[23], ci[20], ci[21], ci[20], ci[21],
    ] {
        assert_eq!(cr.read_d().unwrap(), expected);
    }
    for expected in [1.05, 1.1, 8.0, 22.0] {
        assert_eq!(cr.read_f().unwrap(), expected);
    }
    assert_eq!(cr.read_d().unwrap(), ci[24]);
    assert_eq!(cr.read_d().unwrap(), ci[25]);
    assert_eq!(cr.read_d().unwrap(), ci[26]);
    assert_eq!(cr.read_s().unwrap(), "Shop");
    for &val in &ci[27..=30] {
        assert_eq!(cr.read_d().unwrap(), val);
    }
    assert_eq!(cr.read_d().unwrap(), 0);
    assert_eq!(cr.read_c().unwrap(), ci[31] as u8);
    assert_eq!(cr.read_c().unwrap(), ci[32] as u8);
    assert_eq!(cr.read_c().unwrap(), 0);
    assert_eq!(cr.read_c().unwrap(), ci[33] as u8);
    assert_eq!(cr.read_c().unwrap(), 0);
    assert_eq!(cr.read_c().unwrap(), ci[34] as u8);
    assert_eq!(cr.read_c().unwrap(), ci[35] as u8);
    assert_eq!(cr.read_h().unwrap(), 1);
    assert_eq!(cr.read_h().unwrap(), 3);
    assert_eq!(cr.read_c().unwrap(), 0);
    assert_eq!(cr.read_d().unwrap(), ci[36]);
    assert_eq!(cr.read_c().unwrap(), ci[37] as u8);
    assert_eq!(cr.read_h().unwrap(), i16::MAX, "CharInfo eval_score clamped");
    assert_eq!(cr.read_d().unwrap(), 1_000_000, "unmounted npc id");
    assert_eq!(cr.read_d().unwrap(), ci[7]);
    assert_eq!(cr.read_d().unwrap(), 0);
    assert_eq!(cr.read_c().unwrap(), 6);
    assert_eq!(cr.read_c().unwrap(), 0);
    assert_eq!(cr.read_d().unwrap(), ci[41]);
    assert_eq!(cr.read_c().unwrap(), 1);
    assert_eq!(cr.read_c().unwrap(), 0);
    assert_eq!(cr.read_c().unwrap(), 0);
    assert_eq!(cr.read_d().unwrap(), 0);
    assert_eq!(cr.read_d().unwrap(), 0);
    assert_eq!(cr.read_d().unwrap(), 0);
    assert_eq!(cr.read_d().unwrap(), 0x00ff_ffff);
    assert_checksum_padding(&cbuf, &cr);

    let mut ni = [0i32; NPC_INFO_INTS_LEN];
    for (i, slot) in ni.iter_mut().enumerate() {
        *slot = (i as i32) + 1;
    }
    ni[1] = 1_020_134;
    let nbuf = encode_npc_info(&ni, &[1.2, 11.0, 26.5, 1.05], "Gremlin", "Lv1");
    let mut nr = PacketReader::new(&nbuf);
    assert_eq!(nr.opcode(), Some(0x16));
    for &val in &ni[0..=6] {
        assert_eq!(nr.read_d().unwrap(), val);
    }
    assert_eq!(nr.read_d().unwrap(), 0);
    assert_eq!(nr.read_d().unwrap(), ni[7]);
    assert_eq!(nr.read_d().unwrap(), ni[8]);
    for expected in [
        ni[9], ni[10], ni[9], ni[10], ni[9], ni[10], ni[9], ni[10],
    ] {
        assert_eq!(nr.read_d().unwrap(), expected);
    }
    for expected in [1.05, 1.2, 11.0, 26.5] {
        assert_eq!(nr.read_f().unwrap(), expected);
    }
    assert_eq!(nr.read_d().unwrap(), ni[11]);
    assert_eq!(nr.read_d().unwrap(), ni[12]);
    assert_eq!(nr.read_d().unwrap(), ni[13]);
    assert_eq!(nr.read_c().unwrap(), 1);
    for &val in &ni[14..=17] {
        assert_eq!(nr.read_c().unwrap(), val as u8);
    }
    assert_eq!(nr.read_s().unwrap(), "Gremlin");
    assert_eq!(nr.read_s().unwrap(), "Lv1");
    for _ in 0..3 {
        assert_eq!(nr.read_d().unwrap(), 0);
    }
    assert_eq!(nr.read_d().unwrap(), ni[18]);
    for _ in 0..4 {
        assert_eq!(nr.read_d().unwrap(), 0);
    }
    assert_eq!(nr.read_c().unwrap(), 0);
    assert_eq!(nr.read_c().unwrap(), 0);
    assert_eq!(nr.read_f().unwrap(), 11.0);
    assert_eq!(nr.read_f().unwrap(), 26.5);
    assert_eq!(nr.read_d().unwrap(), 0);
    assert_checksum_padding(&nbuf, &nr);

    let mut pi = [0i32; PET_INFO_INTS_LEN];
    for (i, slot) in pi.iter_mut().enumerate() {
        *slot = (i as i32) + 1;
    }
    pi[0] = 2;
    pi[2] = 12_077;
    pi[38] = 40_000; // rideable encoded as full i32 (no i16 clamp)
    let pbuf = encode_pet_info(&pi, 10.0, 20.0, "Wolf", "Master");
    let mut pr = PacketReader::new(&pbuf);
    assert_eq!(pr.opcode(), Some(0xb1));
    assert_eq!(pr.read_d().unwrap(), 2);
    assert_eq!(pr.read_d().unwrap(), pi[1]);
    assert_eq!(pr.read_d().unwrap(), 1_012_077);
    assert_eq!(pr.read_d().unwrap(), 0);
    for &val in &pi[3..=6] {
        assert_eq!(pr.read_d().unwrap(), val);
    }
    assert_eq!(pr.read_d().unwrap(), 0);
    assert_eq!(pr.read_d().unwrap(), pi[7]);
    assert_eq!(pr.read_d().unwrap(), pi[8]);
    for expected in [
        pi[9], pi[10], pi[9], pi[10], pi[9], pi[10], pi[9], pi[10],
    ] {
        assert_eq!(pr.read_d().unwrap(), expected);
    }
    for expected in [1.0, 1.0, 10.0, 20.0] {
        assert_eq!(pr.read_f().unwrap(), expected);
    }
    for _ in 0..3 {
        assert_eq!(pr.read_d().unwrap(), 0);
    }
    for &val in &pi[11..=15] {
        assert_eq!(pr.read_c().unwrap(), val as u8);
    }
    assert_eq!(pr.read_s().unwrap(), "Wolf");
    assert_eq!(pr.read_s().unwrap(), "Master");
    assert_eq!(pr.read_d().unwrap(), 1);
    for (idx, &val) in pi.iter().enumerate().take(38).skip(16) {
        assert_eq!(pr.read_d().unwrap(), val, "PetInfo int[{idx}]");
    }
    assert_eq!(pr.read_d().unwrap(), pi[9]);
    assert_eq!(pr.read_d().unwrap(), pi[8]);
    assert_eq!(pr.read_d().unwrap(), pi[7]);
    assert_eq!(pr.read_d().unwrap(), 0);
    assert_eq!(pr.read_d().unwrap(), 40_000, "PetInfo rideable");
    assert_eq!(pr.read_c().unwrap(), 0);
    assert_eq!(pr.read_c().unwrap(), 0);
    assert_eq!(pr.read_d().unwrap(), 0);
    assert_eq!(pr.read_d().unwrap(), 0);
    assert_checksum_padding(&pbuf, &pr);

    let mut psu = [0i32; PET_STATUS_UPDATE_INTS_LEN];
    for (i, slot) in psu.iter_mut().enumerate() {
        *slot = (i as i32) + 100;
    }
    let psbuf = encode_pet_status_update(&psu);
    let mut psr = PacketReader::new(&psbuf);
    assert_eq!(psr.opcode(), Some(0xb5));
    for &val in &psu[0..=4] {
        assert_eq!(psr.read_d().unwrap(), val);
    }
    assert_eq!(psr.read_s().unwrap(), "");
    for &val in &psu[5..PET_STATUS_UPDATE_INTS_LEN] {
        assert_eq!(psr.read_d().unwrap(), val);
    }
    assert_checksum_padding(&psbuf, &psr);
}

#[test]
fn combat_status_skill_and_effect_packets_exact_c4_656_layouts() {
    let su = encode_status_update(1001, &[9, 10, 11], &[450.0, 800.0, 3_000_000_000.0]);
    let mut sur = PacketReader::new(&su);
    assert_eq!(sur.opcode(), Some(0x0e));
    assert_eq!(sur.read_d().unwrap(), 1001);
    assert_eq!(sur.read_d().unwrap(), 3);
    assert_eq!((sur.read_d().unwrap(), read_u32_le(&mut sur)), (9, 450));
    assert_eq!((sur.read_d().unwrap(), read_u32_le(&mut sur)), (10, 800));
    assert_eq!(
        (sur.read_d().unwrap(), read_u32_le(&mut sur)),
        (11, 3_000_000_000)
    );
    assert_checksum_padding(&su, &sur);

    let atk = encode_attack(
        10,
        20,
        150,
        0x10,
        1,
        2,
        3,
        &[AttackHit {
            target_id: 21,
            damage: 75,
            flags: 0x04,
        }],
    );
    let mut ar = PacketReader::new(&atk);
    assert_eq!(ar.opcode(), Some(0x05));
    assert_eq!(
        (ar.read_d().unwrap(), ar.read_d().unwrap(), ar.read_d().unwrap()),
        (10, 20, 150)
    );
    assert_eq!(ar.read_c().unwrap(), 0x10);
    assert_eq!(
        (ar.read_d().unwrap(), ar.read_d().unwrap(), ar.read_d().unwrap()),
        (1, 2, 3)
    );
    assert_eq!(ar.read_h().unwrap(), 1);
    assert_eq!(
        (ar.read_d().unwrap(), ar.read_d().unwrap(), ar.read_c().unwrap()),
        (21, 75, 0x04)
    );
    assert_checksum_padding(&atk, &ar);

    let msu = encode_skill_started(10, 20, 1177, 2, 1500, 3000, 100, 200, 300);
    let mut mr = PacketReader::new(&msu);
    assert_eq!(mr.opcode(), Some(0x48));
    for expected in [10, 20, 1177, 2, 1500, 3000, 100, 200, 300] {
        assert_eq!(mr.read_d().unwrap(), expected);
    }
    assert_eq!(mr.read_h().unwrap(), 0);
    assert_eq!(mr.read_h().unwrap(), 0);
    assert_checksum_padding(&msu, &mr);

    let msl = encode_magic_skill_launched(10, 1177, 2, &[20, 21]);
    let mut mlr = PacketReader::new(&msl);
    assert_eq!(mlr.opcode(), Some(0x76));
    for expected in [10, 1177, 2, 2, 20, 21] {
        assert_eq!(mlr.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&msl, &mlr);

    let msc = encode_magic_skill_canceld(10);
    let mut mcr = PacketReader::new(&msc);
    assert_eq!(mcr.opcode(), Some(0x49));
    assert_eq!(mcr.read_d().unwrap(), 10);
    assert_checksum_padding(&msc, &mcr);

    let die = encode_die(42, true, false, true, false);
    let mut dr = PacketReader::new(&die);
    assert_eq!(dr.opcode(), Some(0x06));
    for expected in [42, 1, 0, 1, 0, 1, 0] {
        assert_eq!(dr.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&die, &dr);

    let rev = encode_revive(42);
    let mut rr = PacketReader::new(&rev);
    assert_eq!(rr.opcode(), Some(0x07));
    assert_eq!(rr.read_d().unwrap(), 42);
    assert_checksum_padding(&rev, &rr);

    let sl = encode_skills_list(&[0, 3, 1177, 1, 5, 231]);
    let mut slr = PacketReader::new(&sl);
    assert_eq!(slr.opcode(), Some(0x58));
    assert_eq!(slr.read_d().unwrap(), 2);
    assert_eq!(
        (slr.read_d().unwrap(), slr.read_d().unwrap(), slr.read_d().unwrap()),
        (0, 3, 1177)
    );
    assert_eq!(
        (slr.read_d().unwrap(), slr.read_d().unwrap(), slr.read_d().unwrap()),
        (1, 5, 231)
    );
    assert_checksum_padding(&sl, &slr);

    // Toggle/permanent duration (-1) must NOT be clamped, whereas skill_level MUST clamp 0..=i16::MAX.
    let eff = encode_abnormal_status_update(&[1204, 40_000, 1200, 313, -3, -1]);
    let mut er = PacketReader::new(&eff);
    assert_eq!(er.opcode(), Some(0x7f));
    assert_eq!(er.read_h().unwrap(), 2);
    assert_eq!(
        (er.read_d().unwrap(), er.read_h().unwrap(), er.read_d().unwrap()),
        (1204, i16::MAX, 1200)
    );
    assert_eq!(
        (er.read_d().unwrap(), er.read_h().unwrap(), er.read_d().unwrap()),
        (313, 0, -1)
    );
    assert_checksum_padding(&eff, &er);

    let psp = encode_party_spelled(1, 55, &[1040, 40_000, 600, 312, -2, -1]);
    let mut pspr = PacketReader::new(&psp);
    assert_eq!(pspr.opcode(), Some(0xee));
    assert_eq!(
        (pspr.read_d().unwrap(), pspr.read_d().unwrap(), pspr.read_d().unwrap()),
        (1, 55, 2)
    );
    assert_eq!(
        (pspr.read_d().unwrap(), pspr.read_h().unwrap(), pspr.read_d().unwrap()),
        (1040, i16::MAX, 600)
    );
    assert_eq!(
        (pspr.read_d().unwrap(), pspr.read_h().unwrap(), pspr.read_d().unwrap()),
        (312, 0, -1)
    );
    assert_checksum_padding(&psp, &pspr);
}

#[test]
fn party_pledge_and_door_packets_exact_c4_656_layouts() {
    let p_all = encode_party_small_window_all(
        10,
        3,
        &["Leader", "Member"],
        &[10, 1, 2, 3, 4, 5, 6, 40, 12, 11, 7, 8, 9, 10, 11, 12, 41, 15],
    );
    let mut r = PacketReader::new(&p_all);
    assert_eq!(r.opcode(), Some(0x4e));
    assert_eq!(
        (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
        (10, 3, 2)
    );
    assert_eq!(r.read_d().unwrap(), 10);
    assert_eq!(r.read_s().unwrap(), "Leader");
    for expected in [1, 2, 3, 4, 5, 6, 40, 12, 0, 0] {
        assert_eq!(r.read_d().unwrap(), expected);
    }
    assert_eq!(r.read_d().unwrap(), 11);
    assert_eq!(r.read_s().unwrap(), "Member");
    for expected in [7, 8, 9, 10, 11, 12, 41, 15, 0, 0] {
        assert_eq!(r.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&p_all, &r);

    let p_add = encode_party_small_window_add(10, 3, 12, "New", 1, 2, 3, 4, 5, 6, 30, 5);
    let mut ar = PacketReader::new(&p_add);
    assert_eq!(ar.opcode(), Some(0x4f));
    assert_eq!(
        (ar.read_d().unwrap(), ar.read_d().unwrap(), ar.read_d().unwrap()),
        (10, 3, 12)
    );
    assert_eq!(ar.read_s().unwrap(), "New");
    for expected in [1, 2, 3, 4, 5, 6, 30, 5, 0, 0] {
        assert_eq!(ar.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&p_add, &ar);

    let p_del_all = encode_party_small_window_delete_all();
    assert_eq!(p_del_all[0], 0x50);
    assert_eq!(p_del_all.len(), 8);

    let p_del = encode_party_small_window_delete(12, "New");
    let mut pdr = PacketReader::new(&p_del);
    assert_eq!(pdr.opcode(), Some(0x51));
    assert_eq!(pdr.read_d().unwrap(), 12);
    assert_eq!(pdr.read_s().unwrap(), "New");
    assert_checksum_padding(&p_del, &pdr);

    let p_upd = encode_party_small_window_update(12, "New", 1, 2, 3, 4, 5, 6, 31, 5);
    let mut pur = PacketReader::new(&p_upd);
    assert_eq!(pur.opcode(), Some(0x52));
    assert_eq!(pur.read_d().unwrap(), 12);
    assert_eq!(pur.read_s().unwrap(), "New");
    for expected in [1, 2, 3, 4, 5, 6, 31, 5] {
        assert_eq!(pur.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&p_upd, &pur);

    let p_pos = encode_party_member_position(&[11, 100, 200, -300]);
    let mut ppr = PacketReader::new(&p_pos);
    assert_eq!(ppr.opcode(), Some(0xa7));
    for expected in [1, 11, 100, 200, -300] {
        assert_eq!(ppr.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&p_pos, &ppr);

    let header: [i32; PLEDGE_ALL_HEADER_INTS] = [100, 200, 5, 3, 21, 52, 0, 300, 400];
    let cl_all = encode_pledge_show_member_list_all(
        &header,
        "ClanA",
        "Boss",
        "AllyA",
        &["Boss", "Guard"],
        &[52, 2, 1001, 45, 5, 0],
    );
    let mut clr = PacketReader::new(&cl_all);
    assert_eq!(clr.opcode(), Some(0x53));
    assert_eq!(clr.read_d().unwrap(), 100);
    assert_eq!(clr.read_s().unwrap(), "ClanA");
    assert_eq!(clr.read_s().unwrap(), "Boss");
    for expected in [200, 5, 3, 21, 0, 52, 0, 0, 300] {
        assert_eq!(clr.read_d().unwrap(), expected);
    }
    assert_eq!(clr.read_s().unwrap(), "AllyA");
    for expected in [400, 0, 2] {
        assert_eq!(clr.read_d().unwrap(), expected);
    }
    assert_eq!(clr.read_s().unwrap(), "Boss");
    for expected in [52, 2, 0, 1, 1001] {
        assert_eq!(clr.read_d().unwrap(), expected);
    }
    assert_eq!(clr.read_s().unwrap(), "Guard");
    for expected in [45, 5, 0, 1, 0] {
        assert_eq!(clr.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&cl_all, &clr);

    let cl_upd = encode_pledge_show_member_list_update("Guard", 46, 5, 1002);
    let mut cur = PacketReader::new(&cl_upd);
    assert_eq!(cur.opcode(), Some(0x54));
    assert_eq!(cur.read_s().unwrap(), "Guard");
    for expected in [46, 5, 0, 1, 1002] {
        assert_eq!(cur.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&cl_upd, &cur);

    let cl_add = encode_pledge_show_member_list_add("Recruit", 20, 0, 1003);
    let mut car = PacketReader::new(&cl_add);
    assert_eq!(car.opcode(), Some(0x55));
    assert_eq!(car.read_s().unwrap(), "Recruit");
    for expected in [20, 0, 0, 1, 1003] {
        assert_eq!(car.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&cl_add, &car);

    let cl_del = encode_pledge_show_member_list_delete("Recruit");
    let mut cdr = PacketReader::new(&cl_del);
    assert_eq!(cdr.opcode(), Some(0x56));
    assert_eq!(cdr.read_s().unwrap(), "Recruit");
    assert_checksum_padding(&cl_del, &cdr);

    assert_eq!(encode_pledge_show_member_list_delete_all()[0], 0x82);

    let cl_info = encode_pledge_show_info_update(100, 200, 5, 3, 21, 52, 0, 300, "AllyA", 400);
    let mut cir = PacketReader::new(&cl_info);
    assert_eq!(cir.opcode(), Some(0x88));
    for expected in [100, 200, 5, 3, 21, 0, 52, 0, 0, 300] {
        assert_eq!(cir.read_d().unwrap(), expected);
    }
    assert_eq!(cir.read_s().unwrap(), "AllyA");
    assert_eq!(
        (
            cir.read_d().unwrap(),
            cir.read_d().unwrap(),
            cir.read_d().unwrap(),
        ),
        (400, 0, 0)
    );
    assert_checksum_padding(&cl_info, &cir);

    let door = encode_door_info(7001, 19160001);
    let mut dr = PacketReader::new(&door);
    assert_eq!(dr.opcode(), Some(0x4c));
    assert_eq!(
        (dr.read_d().unwrap(), dr.read_d().unwrap()),
        (7001, 19160001)
    );
    assert_checksum_padding(&door, &dr);

    let door_closed = encode_door_status_update(7001, false, 3, true, 19160001, 10000, 7000);
    let mut dcr = PacketReader::new(&door_closed);
    assert_eq!(dcr.opcode(), Some(0x4d));
    for expected in [7001, 1, 3, 1, 19160001, 10000, 7000] {
        assert_eq!(dcr.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&door_closed, &dcr);
}

#[test]
fn economy_lists_and_private_store_0x9a_enchant_regression() {
    let inv = encode_items_list(true, &[0.0, 9001.0, 75.0, 3_000_000_000.0, 0.0, 1.0, 128.0, 7.0]);
    let mut ir = PacketReader::new(&inv);
    assert_eq!(ir.opcode(), Some(0x1b));
    assert_eq!((ir.read_h().unwrap(), ir.read_h().unwrap()), (1, 1));
    assert_eq!(ir.read_h().unwrap(), 0);
    assert_eq!(ir.read_d().unwrap(), 9001);
    assert_eq!(ir.read_d().unwrap(), 75);
    assert_eq!(read_u32_le(&mut ir), 3_000_000_000);
    assert_eq!(
        (ir.read_h().unwrap(), ir.read_h().unwrap(), ir.read_h().unwrap()),
        (0, 0x00, 1)
    );
    assert_eq!(read_u32_le(&mut ir), 128);
    assert_eq!((ir.read_h().unwrap(), ir.read_h().unwrap()), (7, 0x00));
    assert_checksum_padding(&inv, &ir);

    let pinv = encode_pet_item_list(&[1.0, 9002.0, 3915.0, 5.0, 1.0, 0.0, 0.0, 0.0]);
    let mut pir = PacketReader::new(&pinv);
    assert_eq!(pir.opcode(), Some(0xb2));
    assert_eq!(pir.read_h().unwrap(), 1);
    assert_eq!(pir.read_h().unwrap(), 1);
    assert_eq!(pir.read_d().unwrap(), 9002);
    assert_eq!(pir.read_d().unwrap(), 3915);
    assert_eq!(read_u32_le(&mut pir), 5);
    assert_eq!(
        (pir.read_h().unwrap(), pir.read_h().unwrap(), pir.read_h().unwrap()),
        (1, 0xff, 0)
    );
    assert_eq!(read_u32_le(&mut pir), 0);
    assert_eq!((pir.read_h().unwrap(), pir.read_h().unwrap()), (0, 0));
    assert_checksum_padding(&pinv, &pir);

    let buy = encode_purchase_list(50_000.0, 123.0, &[0.0, 1.0, 75.0, 1.0, 0.0, 128.0, 4.0, 1000.0]);
    let mut br = PacketReader::new(&buy);
    assert_eq!(br.opcode(), Some(0x11));
    assert_eq!(
        (read_u32_le(&mut br), read_u32_le(&mut br), br.read_h().unwrap()),
        (50_000, 123, 1)
    );
    assert_eq!(br.read_h().unwrap(), 0);
    assert_eq!(
        (br.read_d().unwrap(), br.read_d().unwrap(), read_u32_le(&mut br)),
        (1, 75, 1)
    );
    assert_eq!((br.read_h().unwrap(), br.read_h().unwrap()), (0, 0));
    assert_eq!(read_u32_le(&mut br), 128);
    assert_eq!(
        (br.read_h().unwrap(), br.read_h().unwrap(), br.read_h().unwrap()),
        (4, 0, 0)
    );
    assert_eq!(read_u32_le(&mut br), 1000);
    assert_checksum_padding(&buy, &br);

    let sell = encode_sell_list(100.0, &[0.0, 5.0, 57.0, 10.0, 4.0, 0.0, 250.0]);
    let mut sr = PacketReader::new(&sell);
    assert_eq!(sr.opcode(), Some(0x10));
    assert_eq!(
        (read_u32_le(&mut sr), sr.read_d().unwrap(), sr.read_h().unwrap()),
        (100, 0, 1)
    );
    assert_eq!(sr.read_h().unwrap(), 0);
    assert_eq!(
        (sr.read_d().unwrap(), sr.read_d().unwrap(), read_u32_le(&mut sr)),
        (5, 57, 10)
    );
    assert_eq!(
        (sr.read_h().unwrap(), sr.read_h().unwrap(), read_u32_le(&mut sr)),
        (4, 0, 0)
    );
    assert_eq!(
        (sr.read_h().unwrap(), sr.read_h().unwrap(), sr.read_h().unwrap()),
        (0, 0, 0)
    );
    assert_eq!(read_u32_le(&mut sr), 250);
    assert_checksum_padding(&sell, &sr);

    for (op, pkt) in [
        (
            0x41u8,
            encode_ware_house_deposit_list(1, 500, &[0.0, 10.0, 57.0, -9.0, 4.0, 0.0, 3.0]),
        ),
        (
            0x42u8,
            encode_ware_house_withdrawal_list(1, 500, &[0.0, 10.0, 57.0, 5e9, 4.0, 0.0, 3.0]),
        ),
    ] {
        let mut wr = PacketReader::new(&pkt);
        assert_eq!(wr.opcode(), Some(op));
        assert_eq!(
            (wr.read_h().unwrap(), wr.read_d().unwrap(), wr.read_h().unwrap()),
            (1, 500, 1)
        );
        assert_eq!(wr.read_h().unwrap(), 0);
        assert_eq!((wr.read_d().unwrap(), wr.read_d().unwrap()), (10, 57));
        let expected_amt = if op == 0x41 { 0 } else { u32::MAX };
        assert_eq!(read_u32_le(&mut wr), expected_amt);
        assert_eq!(
            (wr.read_h().unwrap(), wr.read_h().unwrap(), read_u32_le(&mut wr)),
            (4, 0, 0)
        );
        assert_eq!(
            (wr.read_h().unwrap(), wr.read_h().unwrap(), wr.read_h().unwrap()),
            (3, 0, 0)
        );
        assert_eq!(wr.read_d().unwrap(), 10);
        assert_checksum_padding(&pkt, &wr);
    }

    let pkg_to = encode_package_to_list(&[(101, "AltOne")]);
    let mut ptor = PacketReader::new(&pkg_to);
    assert_eq!(ptor.opcode(), Some(0xc2));
    assert_eq!(ptor.read_d().unwrap(), 1);
    assert_eq!(
        (ptor.read_d().unwrap(), ptor.read_s().unwrap()),
        (101, "AltOne".to_string())
    );
    assert_checksum_padding(&pkg_to, &ptor);

    let pkg_send = encode_package_sendable_list(101, 500, &[0.0, 10.0, 57.0, -5.0, 4.0, 0.0, 2.0]);
    let mut psr = PacketReader::new(&pkg_send);
    assert_eq!(psr.opcode(), Some(0xc3));
    assert_eq!(
        (psr.read_d().unwrap(), psr.read_d().unwrap(), psr.read_d().unwrap()),
        (101, 500, 1)
    );
    assert_eq!(psr.read_h().unwrap(), 0);
    assert_eq!(
        (psr.read_d().unwrap(), psr.read_d().unwrap(), read_u32_le(&mut psr)),
        (10, 57, 0)
    );
    assert_eq!(
        (psr.read_h().unwrap(), psr.read_h().unwrap(), read_u32_le(&mut psr)),
        (4, 0, 0)
    );
    assert_eq!(
        (psr.read_h().unwrap(), psr.read_h().unwrap(), psr.read_h().unwrap()),
        (2, 0, 0)
    );
    assert_eq!(psr.read_d().unwrap(), 10);
    assert_checksum_padding(&pkg_send, &psr);

    let ms = encode_multi_sell_list_with_enchants(
        500,
        1,
        true,
        40,
        &[1, 40_000, 128, 0, 1, 1],
        &[6],
        &[45_000, 0, 10],
        &[3],
    );
    let mut msr = PacketReader::new(&ms);
    assert_eq!(msr.opcode(), Some(0xd0));
    for expected in [500, 1, 1, 40, 1, 1] {
        assert_eq!(msr.read_d().unwrap(), expected);
    }
    assert_eq!(
        (msr.read_c().unwrap(), msr.read_h().unwrap(), msr.read_h().unwrap()),
        (1, 1, 1)
    );
    assert_eq!(
        read_u16_le(&mut msr),
        40_000,
        "product template id must remain unsigned u16"
    );
    assert_eq!(
        (
            msr.read_d().unwrap(),
            msr.read_h().unwrap(),
            msr.read_d().unwrap(),
            msr.read_h().unwrap()
        ),
        (128, 0, 1, 6)
    );
    assert_eq!(
        read_u16_le(&mut msr),
        45_000,
        "ingredient template id must remain unsigned u16"
    );
    assert_eq!(
        (msr.read_h().unwrap(), msr.read_d().unwrap(), msr.read_h().unwrap()),
        (0, 10, 3)
    );
    assert_checksum_padding(&ms, &msr);

    // REGRESSION: PrivateStoreManageListSell (0x9a) must emit custom1=0, enchant=N, custom2=0
    // in BOTH available and current lists, matching PrivateStoreListSell (0x9b).
    let ps_m_sell = encode_private_store_manage_list_sell(
        77,
        true,
        10_000.0,
        &[0.0, 200.0, 75.0, 1.0, 9.0, 128.0, 5000.0],
        &[0.0, 201.0, 75.0, 1.0, 12.0, 128.0, 9000.0, 5000.0],
    );
    let mut m_sr = PacketReader::new(&ps_m_sell);
    assert_eq!(m_sr.opcode(), Some(0x9a));
    assert_eq!(m_sr.read_d().unwrap(), 77);
    assert_eq!(m_sr.read_d().unwrap(), 1);
    assert_eq!(read_u32_le(&mut m_sr), 10_000);
    assert_eq!(m_sr.read_d().unwrap(), 1);
    assert_eq!(
        (m_sr.read_d().unwrap(), m_sr.read_d().unwrap(), m_sr.read_d().unwrap()),
        (0, 200, 75)
    );
    assert_eq!(read_u32_le(&mut m_sr), 1);
    assert_eq!(
        (m_sr.read_h().unwrap(), m_sr.read_h().unwrap(), m_sr.read_h().unwrap()),
        (0, 9, 0),
        "0x9a available row must place enchant in middle h slot"
    );
    assert_eq!((read_u32_le(&mut m_sr), read_u32_le(&mut m_sr)), (128, 5000));
    assert_eq!(m_sr.read_d().unwrap(), 1);
    assert_eq!(
        (m_sr.read_d().unwrap(), m_sr.read_d().unwrap(), m_sr.read_d().unwrap()),
        (0, 201, 75)
    );
    assert_eq!(read_u32_le(&mut m_sr), 1);
    assert_eq!(
        (m_sr.read_h().unwrap(), m_sr.read_h().unwrap(), m_sr.read_h().unwrap()),
        (0, 12, 0),
        "0x9a current row must place enchant in middle h slot"
    );
    assert_eq!(
        (read_u32_le(&mut m_sr), read_u32_le(&mut m_sr), read_u32_le(&mut m_sr)),
        (128, 9000, 5000)
    );
    assert_checksum_padding(&ps_m_sell, &m_sr);

    // Positive control: 0x9b places enchant in the exact same middle h slot.
    let ps_sell = encode_private_store_list_sell(
        77,
        false,
        10_000.0,
        &[0.0, 201.0, 75.0, 1.0, 12.0, 128.0, 9000.0, 5000.0],
    );
    let mut s_r = PacketReader::new(&ps_sell);
    assert_eq!(s_r.opcode(), Some(0x9b));
    assert_eq!(
        (
            s_r.read_d().unwrap(),
            s_r.read_d().unwrap(),
            read_u32_le(&mut s_r),
            s_r.read_d().unwrap()
        ),
        (77, 0, 10_000, 1)
    );
    assert_eq!(
        (
            s_r.read_d().unwrap(),
            s_r.read_d().unwrap(),
            s_r.read_d().unwrap(),
            read_u32_le(&mut s_r)
        ),
        (0, 201, 75, 1)
    );
    assert_eq!(
        (s_r.read_h().unwrap(), s_r.read_h().unwrap(), s_r.read_h().unwrap()),
        (0, 12, 0)
    );
    assert_eq!(
        (read_u32_le(&mut s_r), read_u32_le(&mut s_r), read_u32_le(&mut s_r)),
        (128, 9000, 5000)
    );
    assert_checksum_padding(&ps_sell, &s_r);

    let ps_m_buy = encode_private_store_manage_list_buy(
        88,
        20_000.0,
        &[1870.0, 50.0, 100.0, 0.0, 4.0],
        &[1870.0, 0.0, 25.0, 100.0, 0.0, 4.0, 150.0],
    );
    let mut mbr = PacketReader::new(&ps_m_buy);
    assert_eq!(mbr.opcode(), Some(0xb7));
    assert_eq!(
        (mbr.read_d().unwrap(), read_u32_le(&mut mbr), mbr.read_d().unwrap()),
        (88, 20_000, 1)
    );
    assert_eq!(
        (
            mbr.read_d().unwrap(),
            mbr.read_h().unwrap(),
            read_u32_le(&mut mbr),
            read_u32_le(&mut mbr)
        ),
        (1870, 0, 50, 100)
    );
    assert_eq!(
        (mbr.read_h().unwrap(), read_u32_le(&mut mbr), mbr.read_h().unwrap()),
        (0, 0, 4)
    );
    assert_eq!(mbr.read_d().unwrap(), 1);
    assert_eq!(
        (
            mbr.read_d().unwrap(),
            mbr.read_h().unwrap(),
            read_u32_le(&mut mbr),
            read_u32_le(&mut mbr)
        ),
        (1870, 0, 25, 100)
    );
    assert_eq!(
        (mbr.read_h().unwrap(), read_u32_le(&mut mbr), mbr.read_h().unwrap()),
        (0, 0, 4)
    );
    assert_eq!((read_u32_le(&mut mbr), read_u32_le(&mut mbr)), (150, 100));
    assert_checksum_padding(&ps_m_buy, &mbr);

    let ps_buy = encode_private_store_list_buy(
        88.0,
        20_000.0,
        &[300.0, 1870.0, 0.0, -7.0, 5e9, 0.0, 4.0, -50.0],
    );
    let mut bsr = PacketReader::new(&ps_buy);
    assert_eq!(bsr.opcode(), Some(0xb8));
    assert_eq!(
        (read_u32_le(&mut bsr), read_u32_le(&mut bsr), bsr.read_d().unwrap()),
        (88, 20_000, 1)
    );
    assert_eq!(
        (bsr.read_d().unwrap(), bsr.read_d().unwrap(), bsr.read_h().unwrap()),
        (300, 1870, 0)
    );
    assert_eq!(read_u32_le(&mut bsr), 0, "negative amount clamped to 0");
    assert_eq!(
        read_u32_le(&mut bsr),
        u32::MAX,
        "overflow ref_price clamped to u32::MAX"
    );
    assert_eq!(
        (bsr.read_h().unwrap(), read_u32_le(&mut bsr), bsr.read_h().unwrap()),
        (0, 0, 4)
    );
    assert_eq!(read_u32_le(&mut bsr), 0, "negative price clamped to 0");
    assert_eq!(read_u32_le(&mut bsr), 0, "repeated clamped amount");
    assert_checksum_padding(&ps_buy, &bsr);
}

#[test]
fn ex_0xfe_packets_and_olympiad_module_parity() {
    let ass = encode_auto_soul_shot(1463, true);
    let mut r = PacketReader::new(&ass);
    assert_eq!(r.opcode(), Some(0xfe));
    assert_eq!(
        (r.read_h().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
        (0x12, 1463, 1)
    );
    assert_checksum_padding(&ass, &r);

    let fs = encode_ex_fishing_start(1, 2, 10, 20, 30);
    let mut fsr = PacketReader::new(&fs);
    assert_eq!(fsr.opcode(), Some(0xfe));
    assert_eq!(fsr.read_h().unwrap(), 0x13);
    for expected in [1, 2, 10, 20, 30] {
        assert_eq!(fsr.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&fs, &fsr);

    let fe = encode_ex_fishing_end(1, false);
    let mut fer = PacketReader::new(&fe);
    assert_eq!(fer.opcode(), Some(0xfe));
    assert_eq!(
        (fer.read_h().unwrap(), fer.read_d().unwrap(), fer.read_c().unwrap()),
        (0x14, 1, 0)
    );
    assert_checksum_padding(&fe, &fer);

    let fsc = encode_ex_fishing_start_combat(1, 60, 500, 1, 2);
    let mut fscr = PacketReader::new(&fsc);
    assert_eq!(fscr.opcode(), Some(0xfe));
    assert_eq!(
        (
            fscr.read_h().unwrap(),
            fscr.read_d().unwrap(),
            fscr.read_d().unwrap(),
            fscr.read_d().unwrap()
        ),
        (0x15, 1, 60, 500)
    );
    assert_eq!(
        (fscr.read_c().unwrap(), fscr.read_c().unwrap()),
        (1, 2)
    );
    assert_checksum_padding(&fsc, &fscr);

    let fhr = encode_ex_fishing_hp_regen(1, 55, 420, 1, 1, 2, 0);
    let mut fhrr = PacketReader::new(&fhr);
    assert_eq!(fhrr.opcode(), Some(0xfe));
    assert_eq!(
        (
            fhrr.read_h().unwrap(),
            fhrr.read_d().unwrap(),
            fhrr.read_d().unwrap(),
            fhrr.read_d().unwrap()
        ),
        (0x16, 1, 55, 420)
    );
    assert_eq!(
        (
            fhrr.read_c().unwrap(),
            fhrr.read_c().unwrap(),
            fhrr.read_c().unwrap(),
            fhrr.read_d().unwrap(),
        ),
        (1, 1, 2, 0)
    );
    assert_checksum_padding(&fhr, &fhrr);

    let smc = encode_ex_storage_max_count(80, 100, 200, 4, 5, 50, 50);
    let mut smcr = PacketReader::new(&smc);
    assert_eq!(smcr.opcode(), Some(0xfe));
    assert_eq!(smcr.read_h().unwrap(), 0x2e);
    for expected in [80, 100, 200, 4, 5, 50, 50] {
        assert_eq!(smcr.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&smc, &smcr);

    // Manor ExShowSeedSetting (0xfe:0x1f) & ExShowCropSetting (0xfe:0x20) use finish(true) checksum padding.
    let seed = encode_ex_show_seed_setting(
        1,
        &[SeedSettingEntry {
            seed_id: 5016,
            level: 10,
            reward1_id: 1864,
            reward2_id: 1865,
            sales_limit: 1000,
            base_price: 100,
            min_price: 60,
            max_price: 1000,
            today_sales: 50,
            today_price: 120,
            next_sales: 60,
            next_price: 130,
        }],
    );
    let mut seedr = PacketReader::new(&seed);
    assert_eq!(seedr.opcode(), Some(0xfe));
    assert_eq!(
        (seedr.read_h().unwrap(), seedr.read_d().unwrap(), seedr.read_d().unwrap()),
        (0x1f, 1, 1)
    );
    assert_eq!(
        (
            seedr.read_d().unwrap(),
            seedr.read_d().unwrap(),
            seedr.read_c().unwrap(),
            seedr.read_d().unwrap(),
            seedr.read_c().unwrap(),
            seedr.read_d().unwrap()
        ),
        (5016, 10, 1, 1864, 1, 1865)
    );
    for expected in [1000, 100, 60, 1000, 50, 120, 60, 130] {
        assert_eq!(seedr.read_d().unwrap(), expected);
    }
    assert_checksum_padding(&seed, &seedr);

    let crop = encode_ex_show_crop_setting(
        2,
        &[CropSettingEntry {
            crop_id: 5068,
            level: 10,
            reward1_id: 1864,
            reward2_id: 1865,
            buy_limit: 500,
            base_price: 200,
            min_price: 120,
            max_price: 2000,
            today_buy: 20,
            today_price: 220,
            today_reward_type: 1,
            next_buy: 30,
            next_price: 230,
            next_reward_type: 2,
        }],
    );
    let mut cropr = PacketReader::new(&crop);
    assert_eq!(cropr.opcode(), Some(0xfe));
    assert_eq!(
        (cropr.read_h().unwrap(), cropr.read_d().unwrap(), cropr.read_d().unwrap()),
        (0x20, 2, 1)
    );
    assert_eq!(
        (
            cropr.read_d().unwrap(),
            cropr.read_d().unwrap(),
            cropr.read_c().unwrap(),
            cropr.read_d().unwrap(),
            cropr.read_c().unwrap(),
            cropr.read_d().unwrap()
        ),
        (5068, 10, 1, 1864, 1, 1865)
    );
    for expected in [500, 200, 120, 2000, 20, 220] {
        assert_eq!(cropr.read_d().unwrap(), expected);
    }
    assert_eq!(cropr.read_c().unwrap(), 1);
    assert_eq!(
        (cropr.read_d().unwrap(), cropr.read_d().unwrap(), cropr.read_c().unwrap()),
        (30, 230, 2)
    );
    assert_checksum_padding(&crop, &cropr);

    assert_eq!(
        encode_ex_olympiad_user_info(1, 77, "Champ", 88, 1500, 2000, 400, 600),
        olympiad::encode_ex_olympiad_user_info(1, 77, "Champ", 88, 1500, 2000, 400, 600)
    );
    assert_eq!(
        encode_ex_olympiad_spelled_info(77, &[(1204, 2, 1200)]),
        olympiad::encode_ex_olympiad_spelled_info(77, &[(1204, 2, 1200)])
    );
    assert_eq!(encode_ex_olympiad_mode(2), olympiad::encode_ex_olympiad_mode(2));
    assert_eq!(
        encode_ex_olympiad_match_end(),
        olympiad::encode_ex_olympiad_match_end()
    );
}

#[test]
fn write_s_strips_embedded_nul_and_reader_rejects_malformed_inputs() {
    let mut w = PacketWriter::new(0x4a);
    w.write_s("Ab\0Cd").write_d(0x1234_5678);
    let raw = w.finish(true);
    let mut r = PacketReader::new(&raw);
    assert_eq!(r.opcode(), Some(0x4a));
    assert_eq!(
        r.read_s().unwrap(),
        "AbCd",
        "embedded NUL must not truncate string"
    );
    assert_eq!(
        r.read_d().unwrap(),
        0x1234_5678,
        "subsequent field must stay aligned"
    );
    // Negative control: raw UTF-16LE bytes for "Ab\0Cd" must be 4 code units + single NUL terminator.
    assert_eq!(
        &raw[1..11],
        &[b'A', 0, b'b', 0, b'C', 0, b'd', 0, 0, 0],
        "embedded NUL must not remain inside encoded string bytes"
    );
    assert_checksum_padding(&raw, &r);

    let mut short = PacketReader::new(&[0x04, 0x01, 0x02]);
    assert_eq!(short.opcode(), Some(0x04));
    assert!(matches!(short.read_d(), Err(WireError::UnexpectedEof { .. })));

    let mut unterm = PacketReader::new(&[0x4a, b'A', 0x00, b'B', 0x00]);
    assert_eq!(unterm.opcode(), Some(0x4a));
    assert!(matches!(
        unterm.read_s(),
        Err(WireError::UnterminatedString { .. })
    ));

    let mut ovf = PacketReader::new(&[0x01, 0x02, 0x03, 0x04]);
    assert_eq!(ovf.opcode(), Some(0x01));
    assert!(matches!(
        ovf.read_b(usize::MAX),
        Err(WireError::UnexpectedEof { .. })
    ));
}

#[test]
fn framing_xor_roundtrip_and_key_game_request_decoders() {
    let payload = encode_revive(987654);
    let mut enc = C4XorCipher::new([0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
    let mut dec = C4XorCipher::new([0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
    enc.enable();
    dec.enable();

    let mut wire_body = payload.clone();
    enc.encrypt_in_place(&mut wire_body);
    assert_ne!(
        wire_body, payload,
        "enabled XOR cipher must transform plaintext"
    );
    let framed = frame_packet(&wire_body).expect("fits frame");

    let mut framer = TcpStreamFramer::new();
    let mut extracted: Vec<Vec<u8>> = Vec::new();
    for byte in framed {
        framer.push_chunk(&[byte], &mut extracted).unwrap();
    }
    assert_eq!(extracted.len(), 1);
    let mut body = unframe_body(&extracted[0]).unwrap().to_vec();
    dec.decrypt_in_place(&mut body);
    assert_eq!(body, payload);
    assert_eq!(framer.push_chunk(&[0x01, 0x00], &mut extracted), Err(1));

    let mut get_on = vec![0x42];
    for v in [10i32, 20, 30, 40] {
        get_on.extend_from_slice(&v.to_le_bytes());
    }
    assert!(matches!(
        decode_game_request(&get_on),
        Ok(GameRequest::GetOnVehicle {
            vehicle_id: 10,
            loc_x: 20,
            loc_y: 30,
            loc_z: 40
        })
    ));

    let mut get_off = vec![0x43];
    for v in [10i32, 20, 30, 40] {
        get_off.extend_from_slice(&v.to_le_bytes());
    }
    assert!(matches!(
        decode_game_request(&get_off),
        Ok(GameRequest::GetOffVehicle {
            vehicle_id: 10,
            loc_x: 20,
            loc_y: 30,
            loc_z: 40
        })
    ));

    let mut mv_v = vec![0x5c];
    for v in [10i32, 20, 30, 40, 50, 60, 70] {
        mv_v.extend_from_slice(&v.to_le_bytes());
    }
    assert!(matches!(
        decode_game_request(&mv_v),
        Ok(GameRequest::MoveToLocationInVehicle {
            vehicle_id: 10,
            dst_x: 20,
            dst_y: 30,
            dst_z: 40,
            orig_x: 50,
            orig_y: 60,
            orig_z: 70
        })
    ));
    assert!(decode_game_request(&mv_v[..17]).is_err());

    let mut stop_v = vec![0x5d];
    for v in [10i32, 20, 30, 40, 50] {
        stop_v.extend_from_slice(&v.to_le_bytes());
    }
    assert!(matches!(
        decode_game_request(&stop_v),
        Ok(GameRequest::CannotMoveAnymoreInVehicle {
            vehicle_id: 10,
            loc_x: 20,
            loc_y: 30,
            loc_z: 40,
            head: 50
        })
    ));
    assert!(decode_game_request(&stop_v[..17]).is_err());

    let mut ex_lead = vec![0xd0];
    ex_lead.extend_from_slice(&4u16.to_le_bytes());
    for ch in "Lead".encode_utf16().chain(std::iter::once(0)) {
        ex_lead.extend_from_slice(&ch.to_le_bytes());
    }
    assert!(matches!(
        decode_game_request(&ex_lead),
        Ok(GameRequest::ChangePartyLeader { ref name }) if name == "Lead"
    ));
    assert_eq!(
        decode_game_request(&[0xee, b'L', 0, 0, 0]),
        Err(RequestDecodeError::UnknownOpcode(0xee))
    );

    let mut ex_ass = vec![0xd0];
    ex_ass.extend_from_slice(&5i16.to_le_bytes());
    ex_ass.extend_from_slice(&1463i32.to_le_bytes());
    ex_ass.extend_from_slice(&1i32.to_le_bytes());
    assert!(matches!(
        decode_game_request(&ex_ass),
        Ok(GameRequest::ExtendedAutoSoulShot {
            item_id: 1463,
            enabled: 1
        })
    ));

    let mut ex_other = vec![0xd0];
    ex_other.extend_from_slice(&0x0099i16.to_le_bytes());
    assert!(matches!(
        decode_game_request(&ex_other),
        Ok(GameRequest::ExtendedOther { sub_opcode: 0x0099 })
    ));

    assert!(matches!(
        decode_game_request(&[0xd0, 0x05, 0x00]),
        Err(RequestDecodeError::Wire(_))
    ));
}
