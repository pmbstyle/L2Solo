#![forbid(unsafe_code)]

//! Property-based fuzzing suite for `l2-c4-protocol`.
//!
//! Covers:
//! 1. All 97 registered inbound GameServer request opcodes (both deterministic 97/97 coverage
//!    and structure-aware fuzzing of every variable-length/conditional decoder) + all 4 Auth
//!    request decoders + `PacketReader` under arbitrary/truncated/extreme offsets.
//! 2. Blowfish-ECB + enabled rolling C4 XOR cipher (with deterministic 32-bit key carry and
//!    positive encryption/key-advance controls) and invalid-input error paths.
//! 3. `TcpStreamFramer` arbitrary chunk-splitting invariance (including `>= 4096`-byte buffer
//!    compaction), `fits_frame` / `MAX_PAYLOAD + 1` bounds, and invalid-length `< 2` recovery.
//! 4. Outbound Auth, GameServer, Entity, Economy, Social, Door, and Seven Signs response encoders
//!    under extreme `f64` (`NaN`/`Inf`/`-Inf`), extreme `i32`, unaligned slices, and full Unicode.
//!
//! Default case count is `proptest`'s 256 (`< 1s` in CI); set `PROPTEST_CASES=100000` for
//! long-running fuzz sweeps.

use l2_c4_protocol::{
    auth::{
        decode_auth_gg_request, decode_auth_login_request, decode_game_login_request,
        decode_server_list_request, encode_auth_gg, encode_game_fail, encode_game_success,
        encode_init_ls, encode_login_fail, encode_login_success, encode_server_list,
    },
    crypto::{blowfish_l2_decipher, blowfish_l2_encipher, C4XorCipher},
    door_packets::{encode_door_info, encode_door_status_update},
    economy_responses::{
        encode_items_list, encode_multi_sell_list, encode_pet_item_list,
        encode_private_store_list_buy, encode_private_store_list_sell,
        encode_private_store_manage_list_buy, encode_private_store_manage_list_sell,
        encode_purchase_list, encode_recipe_book_item_list, encode_recipe_item_make_info,
        encode_recipe_shop_item_info, encode_recipe_shop_manage_list,
        encode_recipe_shop_sell_list, encode_sell_list, encode_trade_other_add,
        encode_trade_own_add, encode_trade_start, encode_ware_house_deposit_list,
        encode_ware_house_withdrawal_list, ITEM_LIST_F64_STRIDE, MULTISELL_ENTRY_I32_STRIDE,
        MULTISELL_ING_I32_STRIDE, PS_LIST_BUY_F64_STRIDE, PS_LIST_SELL_F64_STRIDE,
        PS_MANAGE_BUY_CAND_STRIDE, PS_MANAGE_BUY_ROW_STRIDE, PS_MANAGE_SELL_AVAIL_STRIDE,
        PS_MANAGE_SELL_CUR_STRIDE, PURCHASE_LIST_F64_STRIDE, SELL_LIST_F64_STRIDE,
        TRADE_ITEM_F64_STRIDE, WAREHOUSE_ITEM_F64_STRIDE,
    },
    entity_responses::{
        encode_char_info, encode_char_select_info, encode_char_selected, encode_npc_info,
        encode_pet_info, encode_pet_status_update, encode_user_info, CHAR_INFO_F64S_LEN,
        CHAR_INFO_INTS_LEN, CHAR_SELECTED_INTS_LEN, CHAR_SELECT_F64_STRIDE, CHAR_SELECT_INT_STRIDE,
        NPC_INFO_F64S_LEN, NPC_INFO_INTS_LEN, PET_INFO_INTS_LEN, PET_STATUS_UPDATE_INTS_LEN,
        USER_INFO_F64S_LEN, USER_INFO_INTS_LEN,
    },
    framing::{
        fits_frame, frame_packet, unframe_body, TcpStreamFramer, HEADER_SIZE, MAX_FRAME,
        MAX_PAYLOAD,
    },
    game_requests::{
        decode_clan_war_name, decode_fields, decode_game_request, decode_macro_make,
        decode_pledge_crest, decode_pledge_power, decode_private_store_buy_rows,
        decode_private_store_list_buy_rows, decode_private_store_list_sell_rows,
        decode_private_store_sell_rows, decode_purchase, decode_recipe_shop_list_set, decode_sell,
        decode_set_pledge_crest, decode_speak, decode_warehouse_lines, GameRequest,
        RequestDecodeError, MAX_INVENTORY_CAPACITY,
    },
    game_responses::{
        encode_add_shortcut, encode_attack, encode_console_text, encode_dice,
        encode_ex_storage_max_count, encode_magic_skill_launched, encode_move_to_location,
        encode_party_member_position, encode_pledge_crest, encode_ride, encode_signs_sky,
        encode_skill_cool_time, encode_skill_started, encode_spawn_item, encode_speak,
        encode_ssq_status, encode_status_update, AttackHit, ConsoleParam, SsqStatusParams,
    },
    social_responses::{
        encode_abnormal_status_update, encode_etc_status_update, encode_henna_equip_list,
        encode_henna_info, encode_henna_item_info, encode_macro_list, encode_npc_html,
        encode_party_small_window_all, encode_party_small_window_update, encode_party_spelled,
        encode_pledge_show_info_update, encode_pledge_show_member_list_add,
        encode_pledge_show_member_list_all, encode_pledge_show_member_list_update,
        encode_quest_list, encode_relation_changed, encode_shortcut_init, encode_skills_list,
        MacroCommandEntry, MacroPacketEntry, PARTY_WINDOW_INT_STRIDE, PLEDGE_ALL_HEADER_INTS,
        PLEDGE_MEMBER_INT_STRIDE,
    },
    ssq_status::{encode_ssq_status_page2, encode_ssq_status_page3, encode_ssq_status_page4},
    wire::{
        js_num_to_wire_i16, js_num_to_wire_i32, js_num_to_wire_u8, wire_d_bounded, wire_h_bounded,
        PacketReader, PacketWriter,
    },
};
use proptest::prelude::*;

/// Every inbound GameServer opcode registered in `src/GameServer/Network/Opcodes.js`.
const REGISTERED_GAME_OPCODES: &[u8] = &[
    0x00, 0x01, 0x03, 0x04, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x11, 0x12, 0x14, 0x15,
    0x16, 0x17, 0x1b, 0x1d, 0x1e, 0x1f, 0x21, 0x24, 0x25, 0x26, 0x27, 0x29, 0x2a, 0x2b, 0x2c, 0x2f,
    0x30, 0x31, 0x32, 0x33, 0x35, 0x36, 0x37, 0x38, 0x3c, 0x3f, 0x42, 0x43, 0x45, 0x46, 0x48, 0x4a, 0x4b, 0x4d,
    0x4f, 0x53, 0x55, 0x57, 0x58, 0x59, 0x5c, 0x5d, 0x63, 0x64, 0x66, 0x68, 0x6d, 0x72, 0x73, 0x74, 0x76, 0x77,
    0x79, 0x89, 0x8a, 0x8b, 0x8c, 0x90, 0x91, 0x93, 0x94, 0x96, 0x9d, 0xa7, 0xaa, 0xac, 0xae, 0xaf,
    0xb0, 0xb1, 0xb2, 0xb3, 0xb5, 0xb6, 0xb7, 0xb9, 0xba, 0xbb, 0xbc, 0xc0, 0xc1, 0xc2, 0xc7, 0xcd,
    0xd0,
];

fn fuzz_config() -> ProptestConfig {
    ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

fn extreme_f64() -> impl Strategy<Value = f64> {
    prop_oneof![
        any::<f64>(),
        Just(0.0),
        Just(-0.0),
        Just(f64::NAN),
        Just(f64::INFINITY),
        Just(f64::NEG_INFINITY),
        Just(f64::MAX),
        Just(f64::MIN),
        Just(i32::MAX as f64),
        Just(i32::MIN as f64),
        Just(u32::MAX as f64),
        Just(1e300),
        Just(-1e300),
    ]
}

fn arb_spec() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(vec!['c', 'h', 'd', 's', 'x']), 0..=16)
        .prop_map(|chars| chars.into_iter().collect())
}

fn arb_unicode_string(max_chars: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(any::<char>(), 0..=max_chars)
        .prop_map(|chars| chars.into_iter().collect())
}

fn arb_non_nul_ascii(max_chars: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(0x20u8..=0x7eu8, 0..=max_chars)
        .prop_map(|bytes| String::from_utf8(bytes).unwrap())
}

fn arb_xor_key() -> impl Strategy<Value = [u8; 8]> {
    prop_oneof![
        any::<[u8; 8]>(),
        // Bias low 32-bit word near u32::MAX so multi-packet streams trigger 32-bit carry.
        (0xFFFF_FE00u32..=u32::MAX, any::<[u8; 4]>()).prop_map(|(lo, hi)| {
            let b = lo.to_le_bytes();
            [b[0], b[1], b[2], b[3], hi[0], hi[1], hi[2], hi[3]]
        }),
    ]
}

fn check_valid_encoded_packet(pkt: &[u8], expected_opcode: u8) -> Result<(), TestCaseError> {
    prop_assert!(!pkt.is_empty());
    prop_assert_eq!(pkt[0], expected_opcode);
    prop_assert_eq!(pkt.len() % 4, 0, "L2 packets must always be 4-byte padded");
    Ok(())
}

#[test]
fn all_101_registered_game_opcodes_are_dispatched_never_unknown() {
    assert_eq!(REGISTERED_GAME_OPCODES.len(), 101);
    assert_eq!(
        decode_game_request(&[0xee]),
        Err(RequestDecodeError::UnknownOpcode(0xee))
    );
    let mut padded = [0u8; 64];
    for &op in REGISTERED_GAME_OPCODES {
        let single = [op];
        assert!(
            !matches!(
                decode_game_request(&single),
                Err(RequestDecodeError::UnknownOpcode(_))
            ),
            "opcode 0x{op:02x} returned UnknownOpcode on 1-byte buffer"
        );
        padded[0] = op;
        assert!(
            !matches!(
                decode_game_request(&padded),
                Err(RequestDecodeError::UnknownOpcode(_))
            ),
            "opcode 0x{op:02x} returned UnknownOpcode on 64-byte buffer"
        );
    }
}

proptest! {
    #![proptest_config(fuzz_config())]

    #[test]
    fn fuzz_all_inbound_request_decoders_never_panic(
        raw in prop::collection::vec(any::<u8>(), 0..=256),
        opcode_idx in 0..REGISTERED_GAME_OPCODES.len(),
        spec in arb_spec(),
        count in prop_oneof![0usize..=16, Just(100), Just(148), Just(usize::MAX / 2), Just(usize::MAX)],
        small_count in 0usize..=6,
        reader_offset in prop_oneof![0usize..=300, Just(usize::MAX - 1), Just(usize::MAX)],
        str_a in arb_non_nul_ascii(16),
        str_b in arb_non_nul_ascii(16),
        i_a in any::<i32>(),
        i_b in any::<i32>(),
    ) {
        // 1. Direct arbitrary bytes against dispatch + every specialized decoder.
        let _ = decode_game_request(&raw);
        let _ = decode_fields(&raw, &spec);
        let _ = decode_speak(&raw);
        let _ = decode_purchase(&raw, MAX_INVENTORY_CAPACITY);
        let _ = decode_purchase(&raw, count);
        let _ = decode_sell(&raw, MAX_INVENTORY_CAPACITY);
        let _ = decode_sell(&raw, count);
        let _ = decode_warehouse_lines(&raw);
        let _ = decode_private_store_buy_rows(&raw, count);
        let _ = decode_private_store_sell_rows(&raw, count);
        let _ = decode_private_store_list_buy_rows(&raw, count);
        let _ = decode_private_store_list_sell_rows(&raw, count);
        let _ = decode_recipe_shop_list_set(&raw);
        let _ = decode_macro_make(&raw);
        let _ = decode_pledge_crest(&raw);
        let _ = decode_set_pledge_crest(&raw, count.min(4096));
        let _ = decode_pledge_power(&raw);
        let _ = decode_clan_war_name(&raw);

        // 2. Targeted registered opcode prefix + extended 0xd0 sub-opcode 5.
        let mut prefixed = Vec::with_capacity(raw.len() + 1);
        prefixed.push(REGISTERED_GAME_OPCODES[opcode_idx]);
        prefixed.extend_from_slice(&raw);
        let dispatch_res = decode_game_request(&prefixed);
        prop_assert!(
            !matches!(dispatch_res, Err(RequestDecodeError::UnknownOpcode(_))),
            "registered opcode 0x{:02x} returned UnknownOpcode",
            REGISTERED_GAME_OPCODES[opcode_idx],
        );

        let mut ex_auto_shot = Vec::with_capacity(raw.len() + 3);
        ex_auto_shot.extend_from_slice(&[0xd0, 0x05, 0x00]);
        ex_auto_shot.extend_from_slice(&raw);
        let _ = decode_game_request(&ex_auto_shot);

        // 3. Structure-aware payloads punching past length/count/tag guards into inner loops,
        //    paired with positive roundtrip controls.
        let mut ex_valid = PacketWriter::with_capacity(0xd0, 16);
        ex_valid.write_h(5).write_d(i_a).write_d(i_b);
        let ex_bytes = ex_valid.finish(false);
        prop_assert_eq!(
            decode_game_request(&ex_bytes),
            Ok(GameRequest::ExtendedAutoSoulShot { item_id: i_a, enabled: i_b })
        );

        // Speak (kind = 2 whisper with target string).
        let mut speak_w = PacketWriter::with_capacity(0x38, 64);
        speak_w.write_s(&str_a).write_d(2).write_s(&str_b);
        let speak_valid = speak_w.finish(false);
        let speak_req = decode_speak(&speak_valid).unwrap();
        prop_assert_eq!(speak_req.text, str_a.clone());
        prop_assert_eq!(speak_req.kind, 2);
        prop_assert_eq!(speak_req.target.as_deref(), Some(str_b.as_str()));

        // PledgePower (action = 3 with extra privileges field).
        let mut power_w = PacketWriter::with_capacity(0xc0, 24);
        power_w.write_d(i_a).write_d(3).write_d(i_b);
        let power_valid = power_w.finish(false);
        prop_assert_eq!(decode_pledge_power(&power_valid).unwrap(), Some((i_a, 3, i_b)));

        // Purchase (0x1f): exact 9 + small_count * 8 bytes -> hits inner loop & checks count >= 1.
        let mut buy_buf = Vec::with_capacity(9 + small_count * 8);
        buy_buf.push(0x1f);
        buy_buf.extend_from_slice(&i_a.to_le_bytes());
        buy_buf.extend_from_slice(&(small_count as i32).to_le_bytes());
        for idx in 0..small_count {
            buy_buf.extend_from_slice(&(idx as i32).to_le_bytes());
            buy_buf.extend_from_slice(&i_b.to_le_bytes());
        }
        let buy_parsed = decode_purchase(&buy_buf, MAX_INVENTORY_CAPACITY).unwrap();
        let expected_buy = (small_count >= 1).then_some(small_count * 2);
        prop_assert_eq!(buy_parsed.map(|req| req.items_flat.len()), expected_buy);

        // Sell (0x1e): exact 9 + small_count * 12 bytes -> hits inner loop & checks count >= 1.
        let mut sell_buf = Vec::with_capacity(9 + small_count * 12);
        sell_buf.push(0x1e);
        sell_buf.extend_from_slice(&i_a.to_le_bytes());
        sell_buf.extend_from_slice(&(small_count as i32).to_le_bytes());
        for idx in 0..small_count {
            sell_buf.extend_from_slice(&(idx as i32).to_le_bytes());
            sell_buf.extend_from_slice(&i_a.to_le_bytes());
            sell_buf.extend_from_slice(&i_b.to_le_bytes());
        }
        let sell_parsed = decode_sell(&sell_buf, MAX_INVENTORY_CAPACITY).unwrap();
        let expected_sell = (small_count >= 1).then_some(small_count * 3);
        prop_assert_eq!(sell_parsed.map(|rows| rows.len()), expected_sell);

        // Warehouse & RecipeShopListSet: exact 5 + small_count * 8 bytes.
        let mut wh_buf = Vec::with_capacity(5 + small_count * 8);
        wh_buf.push(0x31);
        wh_buf.extend_from_slice(&(small_count as i32).to_le_bytes());
        for idx in 0..small_count {
            wh_buf.extend_from_slice(&(idx as i32).to_le_bytes());
            wh_buf.extend_from_slice(&i_b.to_le_bytes());
        }
        prop_assert_eq!(decode_warehouse_lines(&wh_buf).map(|v| v.len()), Some(small_count * 2));
        prop_assert_eq!(decode_recipe_shop_list_set(&wh_buf).map(|v| v.len()), Some(small_count * 2));

        // MacroMake (0xc1): valid header + small_count commands.
        let mut macro_w = PacketWriter::with_capacity(0xc1, 128);
        macro_w
            .write_d(i_a)
            .write_s(&str_a)
            .write_s(&str_b)
            .write_s("AC")
            .write_c(1)
            .write_c(small_count as u8);
        for idx in 0..small_count {
            macro_w
                .write_c((idx + 1) as u8)
                .write_c(3)
                .write_d(i_a)
                .write_c(0)
                .write_s(&str_a);
        }
        let macro_valid = macro_w.finish(false);
        let parsed_macro = decode_macro_make(&macro_valid).unwrap().unwrap();
        prop_assert_eq!(parsed_macro.commands.len(), small_count);

        // SetPledgeCrest (0x53) + ClanWarName (0x4d): structured headers + raw bytes.
        let mut crest_buf = Vec::with_capacity(5 + raw.len());
        crest_buf.push(0x53);
        crest_buf.extend_from_slice(&(raw.len() as i32).to_le_bytes());
        crest_buf.extend_from_slice(&raw);
        let _ = decode_set_pledge_crest(&crest_buf, 256);

        let mut war_valid = Vec::with_capacity(3 + str_a.len() * 2);
        war_valid.push(0x4d);
        for cu in str_a.encode_utf16() {
            war_valid.extend_from_slice(&cu.to_le_bytes());
        }
        war_valid.extend_from_slice(&[0u8, 0u8]);
        let war_decoded = decode_clan_war_name(&war_valid).unwrap();
        prop_assert_eq!(war_decoded.as_deref(), Some(str_a.as_str()));
        war_valid.push(0u8);
        prop_assert_eq!(decode_clan_war_name(&war_valid).unwrap(), None);

        // 4. All 4 AuthServer inbound request decoders.
        let _ = decode_auth_gg_request(&raw);
        let _ = decode_auth_login_request(&raw);
        let _ = decode_server_list_request(&raw);
        let _ = decode_game_login_request(&raw);

        // 5. PacketReader with arbitrary out-of-bounds / usize::MAX offsets.
        let mut r = PacketReader::new_from_offset(&raw, reader_offset);
        let _ = r.read_c();
        let _ = r.read_h();
        let _ = r.read_d();
        let _ = r.read_f();
        let _ = r.read_s();
        let _ = r.read_b(count);
    }

    #[test]
    fn fuzz_blowfish_and_c4_xor_roundtrip_and_error_guards(
        valid_key in prop::collection::vec(any::<u8>(), 1..=56),
        blocks in 0usize..=32,
        mut block_bytes in prop::collection::vec(any::<u8>(), 256..=256),
        bad_key in prop_oneof![
            Just(Vec::new()),
            prop::collection::vec(any::<u8>(), 57..=80),
        ],
        unaligned_rem in 1usize..=7,
        xor_key in arb_xor_key(),
        xor_pkts in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..=160), 1..=10),
    ) {
        let len = blocks * 8;
        block_bytes.truncate(len);

        // Blowfish-ECB roundtrip for all valid keys (1..=56 bytes) and 8-byte-aligned buffers.
        let enc = blowfish_l2_encipher(&valid_key, &block_bytes).unwrap();
        prop_assert_eq!(enc.len(), block_bytes.len());
        let dec = blowfish_l2_decipher(&valid_key, &enc).unwrap();
        prop_assert_eq!(dec, block_bytes);

        // Invalid key length (0 or > 56 bytes) must fail cleanly without panicking.
        prop_assert!(blowfish_l2_encipher(&bad_key, &enc).is_err());
        prop_assert!(blowfish_l2_decipher(&bad_key, &enc).is_err());

        // Non-8-byte-aligned payload must fail cleanly without panicking.
        let mut unaligned = enc;
        unaligned.resize(unaligned.len() + unaligned_rem, 0xAA);
        prop_assert!(blowfish_l2_encipher(&valid_key, &unaligned).is_err());
        prop_assert!(blowfish_l2_decipher(&valid_key, &unaligned).is_err());

        // C4 rolling XOR roundtrip with cipher explicitly ENABLED + positive key-roll control
        // (including 32-bit carry on low key word via arb_xor_key).
        let mut enc_xor = C4XorCipher::new(xor_key);
        let mut dec_xor = C4XorCipher::new(xor_key);
        enc_xor.enable();
        dec_xor.enable();
        prop_assert!(enc_xor.is_enabled());
        prop_assert!(dec_xor.is_enabled());

        let mut expected_k0 = u32::from_le_bytes([xor_key[0], xor_key[1], xor_key[2], xor_key[3]]);
        for pkt in xor_pkts {
            let mut buf = pkt.clone();
            enc_xor.encrypt_in_place(&mut buf);
            if !pkt.is_empty() {
                // Positive control: proves encryption actually XORed byte 0 with current rolling key.
                prop_assert_eq!(buf[0], pkt[0] ^ (expected_k0 as u8));
            }
            expected_k0 = expected_k0.wrapping_add(pkt.len() as u32);
            dec_xor.decrypt_in_place(&mut buf);
            prop_assert_eq!(buf, pkt);
        }
    }

    #[test]
    fn fuzz_tcp_stream_framer_chunk_invariance_and_corrupt_streams(
        payloads in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..=600), 1..=16),
        splits in prop::collection::vec(0usize..=256, 1..=48),
        corrupt_chunks in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..=64), 1..=8),
    ) {
        // 1. Any valid frame sequence (up to ~9.6 KiB, hitting >= 4096 read_pos compaction)
        //    split at arbitrary chunk boundaries reassembles identically.
        let mut expected_frames = Vec::with_capacity(payloads.len());
        let mut stream = Vec::new();
        for p in &payloads {
            prop_assert!(fits_frame(p));
            let framed = frame_packet(p).unwrap();
            prop_assert_eq!(unframe_body(&framed).unwrap(), p.as_slice());
            stream.extend_from_slice(&framed);
            expected_frames.push(framed);
        }

        let mut framer = TcpStreamFramer::new();
        let mut out = Vec::new();
        let mut cursor = 0usize;
        for step in splits {
            if cursor >= stream.len() {
                break;
            }
            let end = cursor.saturating_add(step).min(stream.len());
            framer.push_chunk(&stream[cursor..end], &mut out).unwrap();
            cursor = end;
        }
        if cursor < stream.len() {
            framer.push_chunk(&stream[cursor..], &mut out).unwrap();
        }
        prop_assert_eq!(out, expected_frames);
        prop_assert_eq!(framer.pending_bytes(), 0);

        // 2. Arbitrary corrupt byte chunks never panic; on Err(bad_size), bad_size < 2 and cleared.
        let mut corrupt_framer = TcpStreamFramer::new();
        let mut corrupt_out = Vec::new();
        for chunk in &corrupt_chunks {
            let _ = unframe_body(chunk);
            match corrupt_framer.push_chunk(chunk, &mut corrupt_out) {
                Ok(()) => {
                    prop_assert!(corrupt_framer.pending_bytes() <= MAX_FRAME);
                }
                Err(bad_size) => {
                    prop_assert!((bad_size as usize) < HEADER_SIZE);
                    prop_assert_eq!(corrupt_framer.pending_bytes(), 0);
                }
            }
        }
    }

    #[test]
    fn fuzz_wire_numeric_conversions_and_response_encoders_never_panic(
        f in extreme_f64(),
        a in any::<i32>(),
        b in any::<i32>(),
        server_id in any::<u8>(),
        flag in any::<bool>(),
        text in arb_unicode_string(24),
        title in arb_unicode_string(18),
        small_ints in prop::collection::vec(any::<i32>(), 0..=25),
        small_f64s in prop::collection::vec(extreme_f64(), 0..=25),
        raw_bytes in prop::collection::vec(any::<u8>(), 0..=64),
    ) {
        // Wire numeric boundary functions must never panic on any f64 bit pattern.
        let wd = wire_d_bounded(f);
        let wh = wire_h_bounded(f);
        prop_assert!(wh >= 0);
        if !f.is_finite() || f <= 0.0 {
            prop_assert_eq!(wd, 0);
            prop_assert_eq!(wh, 0);
        }
        let _ = js_num_to_wire_i32(f);
        let _ = js_num_to_wire_i16(f);
        let _ = js_num_to_wire_u8(f);

        // Auth responses.
        check_valid_encoded_packet(&encode_init_ls(a, b, &[0xAB; 128]), 0x00)?;
        check_valid_encoded_packet(&encode_login_fail(a), 0x01)?;
        check_valid_encoded_packet(&encode_login_success(a, b), 0x03)?;
        check_valid_encoded_packet(&encode_server_list(1, [127, 0, 0, 1], 7777, 1, 200), 0x04)?;
        check_valid_encoded_packet(&encode_game_fail(a), 0x06)?;
        check_valid_encoded_packet(&encode_game_success(a, b, server_id), 0x07)?;
        check_valid_encoded_packet(&encode_auth_gg(a), 0x0b)?;

        // Core GameServer, Door, and Seven Signs responses (including unaligned slices).
        check_valid_encoded_packet(&encode_move_to_location(a, b, 0, 0, 10, 20, 30), 0x01)?;
        let hits = [AttackHit { target_id: b, damage: a, flags: 1 }];
        check_valid_encoded_packet(&encode_attack(a, b, 10, 0, 0, 0, 0, &hits), 0x05)?;
        check_valid_encoded_packet(&encode_spawn_item(a, b, 1, 2, 3, i32::from(flag), a), 0x0b)?;
        check_valid_encoded_packet(&encode_status_update(a, &small_ints, &small_f64s), 0x0e)?;
        check_valid_encoded_packet(&encode_add_shortcut(a, b, a, b, 0), 0x44)?;
        check_valid_encoded_packet(&encode_skill_started(a, b, a, b, 100, 200, 1, 2, 3), 0x48)?;
        check_valid_encoded_packet(&encode_speak(a, b, &text, &title), 0x4a)?;
        check_valid_encoded_packet(&encode_console_text(a, &[
            ConsoleParam::Text(&text),
            ConsoleParam::Int { kind: 1, value: b },
            ConsoleParam::Skill { id: a, level: b },
        ]), 0x64)?;
        check_valid_encoded_packet(&encode_pledge_crest(a, &raw_bytes), 0x6c)?;
        check_valid_encoded_packet(&encode_magic_skill_launched(a, b, 1, &small_ints), 0x76)?;
        check_valid_encoded_packet(&encode_ride(a, flag, b), 0x86)?;
        check_valid_encoded_packet(&encode_party_member_position(&small_ints), 0xa7)?;
        check_valid_encoded_packet(&encode_skill_cool_time(&small_ints), 0xc1)?;
        check_valid_encoded_packet(&encode_dice(a, b, a, 1, 2, 3), 0xd4)?;
        check_valid_encoded_packet(&encode_signs_sky(a & 3), 0xf8)?;
        check_valid_encoded_packet(&encode_ex_storage_max_count(a, b, a, b, a, b, a), 0xfe)?;
        check_valid_encoded_packet(&encode_ssq_status(&SsqStatusParams {
            period: (a & 3) as u8,
            cycle: b,
            period_message: 1183,
            remaining_message: 1286,
            player_cabal: 1,
            player_seal: 2,
            player_stone_contrib: a,
            player_adena_collect: b,
            dusk_stone_score: 100,
            dusk_festival_score: 50,
            dusk_total_score: 150,
            dusk_percent: 40,
            dawn_stone_score: 200,
            dawn_festival_score: 50,
            dawn_total_score: 250,
            dawn_percent: 60,
        }), 0xf5)?;
        check_valid_encoded_packet(&encode_door_info(a, b), 0x4c)?;
        check_valid_encoded_packet(&encode_door_status_update(a, flag, b, !flag, a, b, a), 0x4d)?;
        let p2_counts: [u8; 10] = [(b as u8), (a as u8), 0, 1, 2, 255, 0, 0, 0, 0];
        check_valid_encoded_packet(
            &encode_ssq_status_page2((a & 3) as u8, &[10, 20, 30, 40, 50], &[a; 10], &p2_counts, &[text.as_str(), title.as_str()]),
            0xf5,
        )?;
        check_valid_encoded_packet(&encode_ssq_status_page3(1, [1, 2, 0], [40, 50, 60], [60, 50, 40]), 0xf5)?;
        check_valid_encoded_packet(&encode_ssq_status_page4(4, 1, 2, [2, 1, 0], [1289, 1290, 1291]), 0xf5)?;

        // Entity responses.
        check_valid_encoded_packet(&encode_user_info(&[a; USER_INFO_INTS_LEN], &[f; USER_INFO_F64S_LEN], &text, &title, &[1, 2]), 0x04)?;
        check_valid_encoded_packet(&encode_char_info(&[a; CHAR_INFO_INTS_LEN], &[f; CHAR_INFO_F64S_LEN], &text, &title, &[1]), 0x03)?;
        check_valid_encoded_packet(&encode_npc_info(&[a; NPC_INFO_INTS_LEN], &[f; NPC_INFO_F64S_LEN], &text, &title), 0x16)?;
        check_valid_encoded_packet(&encode_pet_info(&[a; PET_INFO_INTS_LEN], f, f, &text, &title), 0xb1)?;
        check_valid_encoded_packet(&encode_pet_status_update(&[a; PET_STATUS_UPDATE_INTS_LEN]), 0xb5)?;
        check_valid_encoded_packet(
            &encode_char_select_info(&[text.as_str()], &[title.as_str()], &[a; CHAR_SELECT_INT_STRIDE], &[f; CHAR_SELECT_F64_STRIDE]),
            0x13,
        )?;
        check_valid_encoded_packet(&encode_char_selected(&[a; CHAR_SELECTED_INTS_LEN], f, f, &text, &title), 0x15)?;

        // Economy responses (including negative/oversized multisell ing counts & unaligned slices).
        check_valid_encoded_packet(&encode_items_list(flag, &[f; ITEM_LIST_F64_STRIDE]), 0x1b)?;
        check_valid_encoded_packet(&encode_pet_item_list(&[f; ITEM_LIST_F64_STRIDE]), 0xb2)?;
        check_valid_encoded_packet(&encode_trade_start(a, &[f; TRADE_ITEM_F64_STRIDE]), 0x1e)?;
        check_valid_encoded_packet(&encode_trade_own_add(&[f; TRADE_ITEM_F64_STRIDE]), 0x20)?;
        check_valid_encoded_packet(&encode_trade_other_add(&[f; TRADE_ITEM_F64_STRIDE]), 0x21)?;
        check_valid_encoded_packet(&encode_ware_house_deposit_list(1, a, &[f; WAREHOUSE_ITEM_F64_STRIDE]), 0x41)?;
        check_valid_encoded_packet(&encode_ware_house_withdrawal_list(2, a, &[f; WAREHOUSE_ITEM_F64_STRIDE]), 0x42)?;
        check_valid_encoded_packet(&encode_sell_list(f, &[f; SELL_LIST_F64_STRIDE]), 0x10)?;
        check_valid_encoded_packet(&encode_purchase_list(f, f, &[f; PURCHASE_LIST_F64_STRIDE]), 0x11)?;
        let ms_entry = [a, 1, 0, 0, 1, b];
        let ms_ing = [57, 0, 100];
        let _ = MULTISELL_ENTRY_I32_STRIDE + MULTISELL_ING_I32_STRIDE;
        check_valid_encoded_packet(&encode_multi_sell_list(a, 1, flag, 40, &ms_entry, &ms_ing), 0xd0)?;
        check_valid_encoded_packet(&encode_private_store_list_buy(f, f, &[f; PS_LIST_BUY_F64_STRIDE]), 0xb8)?;
        check_valid_encoded_packet(&encode_private_store_list_sell(a, flag, f, &[f; PS_LIST_SELL_F64_STRIDE]), 0x9b)?;
        check_valid_encoded_packet(
            &encode_private_store_manage_list_buy(a, f, &[f; PS_MANAGE_BUY_CAND_STRIDE], &[f; PS_MANAGE_BUY_ROW_STRIDE]),
            0xb7,
        )?;
        check_valid_encoded_packet(
            &encode_private_store_manage_list_sell(a, flag, f, &[f; PS_MANAGE_SELL_AVAIL_STRIDE], &[f; PS_MANAGE_SELL_CUR_STRIDE]),
            0x9a,
        )?;
        check_valid_encoded_packet(&encode_recipe_book_item_list(flag, a, &small_ints), 0xd6)?;
        check_valid_encoded_packet(&encode_recipe_item_make_info(a, flag, b, a, -1), 0xd7)?;
        check_valid_encoded_packet(&encode_recipe_shop_manage_list(flag, f, f, &small_f64s, &small_f64s), 0xd8)?;
        check_valid_encoded_packet(&encode_recipe_shop_sell_list(f, f, f, f, &small_f64s), 0xd9)?;
        check_valid_encoded_packet(&encode_recipe_shop_item_info(a, b, a, b, 1, 0), 0xda)?;

        // Social responses (unaligned slices + both Some and None macro entries).
        check_valid_encoded_packet(&encode_abnormal_status_update(&small_ints), 0x7f)?;
        check_valid_encoded_packet(&encode_party_spelled(0, a, &small_ints), 0xee)?;
        check_valid_encoded_packet(&encode_etc_status_update(a, b, 0, 0, 0), 0xf3)?;
        check_valid_encoded_packet(&encode_henna_equip_list(a, &small_ints), 0xe2)?;
        check_valid_encoded_packet(&encode_henna_info([1, 2, 3, 4, 5, 6], &small_ints), 0xe4)?;
        check_valid_encoded_packet(&encode_henna_item_info(a, b, 10, a, b, [10; 6], [11; 6]), 0xe3)?;
        let cmd = MacroCommandEntry { cmd_type: 3, d1: a, d2: 0, command: &text };
        let macro_entry = MacroPacketEntry {
            id: a,
            name: &text,
            descr: &title,
            acronym: "AC",
            icon: 1,
            commands: &[cmd],
        };
        check_valid_encoded_packet(&encode_macro_list(1, 1, Some(&macro_entry)), 0xe7)?;
        check_valid_encoded_packet(&encode_macro_list(1, 0, None), 0xe7)?;
        check_valid_encoded_packet(&encode_npc_html(a, &text), 0x0f)?;
        check_valid_encoded_packet(&encode_party_small_window_all(a, 0, &[text.as_str()], &[b; PARTY_WINDOW_INT_STRIDE]), 0x4e)?;
        check_valid_encoded_packet(&encode_party_small_window_update(a, &text, b, b, a, a, b, b, 40, 0), 0x52)?;
        check_valid_encoded_packet(&encode_pledge_show_info_update(a, b, 5, 0, 0, 1, 0, 0, &title, 0), 0x88)?;
        check_valid_encoded_packet(&encode_pledge_show_member_list_add(&text, 40, 0, a), 0x55)?;
        check_valid_encoded_packet(&encode_pledge_show_member_list_update(&text, 40, 0, a), 0x54)?;
        check_valid_encoded_packet(
            &encode_pledge_show_member_list_all(&[a; PLEDGE_ALL_HEADER_INTS], &text, &title, "", &[text.as_str()], &[b; PLEDGE_MEMBER_INT_STRIDE]),
            0x53,
        )?;
        check_valid_encoded_packet(&encode_quest_list(&small_ints), 0x80)?;
        check_valid_encoded_packet(&encode_relation_changed(a, b, 1, 0, 0), 0xce)?;
        check_valid_encoded_packet(&encode_shortcut_init(&small_ints), 0x45)?;
        check_valid_encoded_packet(&encode_skills_list(&small_ints), 0x58)?;
    }
}

#[test]
fn frame_packet_rejects_oversized_payload() {
    let max_ok = vec![0u8; MAX_PAYLOAD];
    assert!(fits_frame(&max_ok));
    assert_eq!(frame_packet(&max_ok).unwrap().len(), MAX_FRAME);

    let oversize = vec![0u8; MAX_PAYLOAD + 1];
    assert!(!fits_frame(&oversize));
    assert!(frame_packet(&oversize).is_none());
}
