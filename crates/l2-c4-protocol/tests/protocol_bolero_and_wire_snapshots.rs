#![forbid(unsafe_code)]
//! Pillar 2 full-frame (up to `MAX_PAYLOAD = 65_533` B) `bolero` fuzz/property harnesses
//! and `insta` encoder byte-offset regression-lock snapshots for `l2-c4-protocol`.
//!
//! Complements bounded `#[cfg(kani)]` harnesses (capped at `<= 16` B due to CBMC `Vec` limits)
//! by exercising 64-KB multi-frame stream reassembly (including `read_pos >= 4096` compaction),
//! rolling C4 XOR stream encryption with arbitrary keys and `u32::MAX` counter wraparound,
//! all 10 variable-length `decode_game_request` collection caps at exact `MAX` / `MAX + 1`
//! boundaries plus structured and raw fuzzing, and Rust encoder wire-offset regression locks.

use l2_c4_protocol::auth::{encode_login_success, encode_server_list};
use l2_c4_protocol::crypto::C4XorCipher;
use l2_c4_protocol::economy_responses::{
    encode_items_list, encode_trade_own_add, encode_trade_start, TRADE_ITEM_F64_STRIDE,
};
use l2_c4_protocol::framing::{
    fits_frame, frame_packet, unframe_body, TcpStreamFramer, HEADER_SIZE, MAX_PAYLOAD,
};
use l2_c4_protocol::game_requests::{
    decode_game_request, GameRequest, MAX_INVENTORY_CAPACITY, MAX_MACRO_COMMANDS,
    MAX_PRIVATE_STORE_ROWS, MAX_RECIPE_SHOP_ENTRIES, MAX_WAREHOUSE_LINES,
};
use l2_c4_protocol::wire::{PacketReader, PacketWriter};

/// Disassembles a raw L2 C4 packet payload into a deterministic 4-byte aligned offset table
/// (`@OOOO: hh hh hh hh`) so any 1-byte or 2-byte (`write_h` vs `write_d`) shift produces an
/// immediate structural snapshot diff.
fn disassemble_c4_wire(label: &str, payload: &[u8]) -> String {
    let opcode = payload.first().copied().unwrap_or(0);
    let mut out = format!("{label}: len={} opcode=0x{opcode:02x}\n", payload.len());
    for (idx, chunk) in payload.chunks(4).enumerate() {
        let mut hex = String::with_capacity(11);
        for (i, b) in chunk.iter().enumerate() {
            if i > 0 {
                hex.push(' ');
            }
            hex.push_str(&format!("{b:02x}"));
        }
        out.push_str(&format!("@{:04}: {hex:<11}\n", idx * 4));
    }
    out
}

/// Expands `body_seed` to `desired_len` bytes (`<= MAX_PAYLOAD`) without coupling `out[0]`
/// (the opcode byte) to `desired_len` or to chunk step parameters.
fn expand_decoupled_payload(body_seed: &[u8], desired_len: usize) -> Vec<u8> {
    let target = desired_len.min(MAX_PAYLOAD);
    if target == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(target);
    if body_seed.is_empty() {
        out.resize(target, 0xa5);
        return out;
    }
    // Preserve `body_seed` prefix verbatim (so `body_seed[0]` directly controls opcode `0x00..=0xff`),
    // then fill remaining bytes deterministically via SplitMix-style mixing over `body_seed`.
    let prefix = target.min(body_seed.len());
    out.extend_from_slice(&body_seed[..prefix]);
    let mut state = 0x9e37_79b9_7f4a_7c15_u64 ^ (body_seed[0] as u64);
    let mut idx = 0usize;
    while out.len() < target {
        state = state
            .wrapping_add(0x9e37_79b9_7f4a_7c15)
            .wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = body_seed[idx % body_seed.len()] ^ ((state >> 32) as u8);
        out.push(mixed);
        idx += 1;
    }
    out
}

fn finish_unpadded(w: PacketWriter) -> Vec<u8> {
    let raw_len = w.len();
    let mut bytes = w.finish(false);
    bytes.truncate(raw_len);
    bytes
}

fn build_variable_count_request(kind: u8, count: usize, fill: i32) -> Vec<u8> {
    let count_i32 = i32::try_from(count).expect("bounded test count fits i32");
    match kind % 10 {
        // 0: Sell (0x1e) -> list_id(D) + count(D) + count * (obj_id, self_id, amount)
        0 => {
            let mut w = PacketWriter::with_capacity(0x1e, 9 + count * 12);
            w.write_d(1).write_d(count_i32);
            for i in 0..count {
                let v = fill.wrapping_add(i32::try_from(i).unwrap_or(0));
                w.write_d(v).write_d(57).write_d(10);
            }
            finish_unpadded(w)
        }
        // 1: Purchase (0x1f) -> list_id(D) + count(D) + count * (self_id, amount)
        1 => {
            let mut w = PacketWriter::with_capacity(0x1f, 9 + count * 8);
            w.write_d(1).write_d(count_i32);
            for i in 0..count {
                let v = fill.wrapping_add(i32::try_from(i).unwrap_or(0));
                w.write_d(v).write_d(1);
            }
            finish_unpadded(w)
        }
        // 2: WarehouseDeposit (0x31) -> count(D) + count * (obj_id, amount)
        2 => {
            let mut w = PacketWriter::with_capacity(0x31, 5 + count * 8);
            w.write_d(count_i32);
            for i in 0..count {
                w.write_d(100 + i32::try_from(i).unwrap_or(0)).write_d(5);
            }
            finish_unpadded(w)
        }
        // 3: WarehouseWithdraw (0x32) -> count(D) + count * (obj_id, amount)
        3 => {
            let mut w = PacketWriter::with_capacity(0x32, 5 + count * 8);
            w.write_d(count_i32);
            for i in 0..count {
                w.write_d(200 + i32::try_from(i).unwrap_or(0)).write_d(5);
            }
            finish_unpadded(w)
        }
        // 4: PrivateStoreListSell (0x74) -> package_sale(D) + count(D) + count * (obj_id, qty, price)
        4 => {
            let mut w = PacketWriter::with_capacity(0x74, 9 + count * 12);
            w.write_d(1).write_d(count_i32);
            for i in 0..count {
                w.write_d(300 + i32::try_from(i).unwrap_or(0))
                    .write_d(1)
                    .write_d(500);
            }
            finish_unpadded(w)
        }
        // 5: PrivateStoreBuy (0x79) -> merchant_id(D) + count(D) + count * (obj_id, qty, price)
        5 => {
            let mut w = PacketWriter::with_capacity(0x79, 9 + count * 12);
            w.write_d(44).write_d(count_i32);
            for i in 0..count {
                w.write_d(400 + i32::try_from(i).unwrap_or(0))
                    .write_d(1)
                    .write_d(750);
            }
            finish_unpadded(w)
        }
        // 6: PrivateStoreListBuy (0x91) -> count(D) + count * (self_id:D, enchant:H, unk:H, qty:D, price:D)
        6 => {
            let mut w = PacketWriter::with_capacity(0x91, 5 + count * 16);
            w.write_d(count_i32);
            for i in 0..count {
                w.write_d(1864 + i32::try_from(i).unwrap_or(0))
                    .write_h(3)
                    .write_h(0)
                    .write_d(2)
                    .write_d(1_000);
            }
            finish_unpadded(w)
        }
        // 7: PrivateStoreSell (0x96) -> merchant_id(D) + count(D) + count * (obj:D, self:D, u1:H, u2:H, qty:D, price:D)
        7 => {
            let mut w = PacketWriter::with_capacity(0x96, 9 + count * 20);
            w.write_d(88).write_d(count_i32);
            for i in 0..count {
                w.write_d(700 + i32::try_from(i).unwrap_or(0))
                    .write_d(129)
                    .write_h(0)
                    .write_h(0)
                    .write_d(1)
                    .write_d(900);
            }
            finish_unpadded(w)
        }
        // 8: RecipeShopListSet (0xb2) -> count(D) + count * (recipe_id:D, price:D)
        8 => {
            let mut w = PacketWriter::with_capacity(0xb2, 5 + count * 8);
            w.write_d(count_i32);
            for i in 0..count {
                w.write_d(50 + i32::try_from(i).unwrap_or(0)).write_d(1_200);
            }
            finish_unpadded(w)
        }
        // 9: MacroMake (0xc1) -> id(D) + name(S) + descr(S) + acronym(S) + icon(C) + count(C) + commands
        _ => {
            let mut w = PacketWriter::with_capacity(0xc1, 32 + count * 16);
            w.write_d(1)
                .write_s("M")
                .write_s("D")
                .write_s("A")
                .write_c(0)
                .write_c(u8::try_from(count.min(255)).unwrap_or(255));
            for i in 0..count.min(255) {
                w.write_c(u8::try_from(i % 250).unwrap_or(0))
                    .write_c(1)
                    .write_d(fill)
                    .write_c(0)
                    .write_s("/sit");
            }
            finish_unpadded(w)
        }
    }
}

fn assert_decoded_request_within_caps(req: &GameRequest) -> Option<u8> {
    match req {
        GameRequest::Sell {
            items_flat: Some(v),
        } => {
            assert!(v.len() <= MAX_INVENTORY_CAPACITY * 3);
            Some(0)
        }
        GameRequest::Purchase(Some(p)) => {
            assert!(p.items_flat.len() <= MAX_INVENTORY_CAPACITY * 2);
            Some(1)
        }
        GameRequest::WarehouseDeposit {
            pairs_flat: Some(v),
        } => {
            assert!(v.len() <= MAX_WAREHOUSE_LINES * 2);
            Some(2)
        }
        GameRequest::WarehouseWithdraw {
            pairs_flat: Some(v),
        } => {
            assert!(v.len() <= MAX_WAREHOUSE_LINES * 2);
            Some(3)
        }
        GameRequest::PrivateStoreListSell {
            parsed: Some((_, v)),
        } => {
            assert!(v.len() <= MAX_PRIVATE_STORE_ROWS * 3);
            Some(4)
        }
        GameRequest::PrivateStoreBuy {
            parsed: Some((_, v)),
        } => {
            assert!(v.len() <= MAX_PRIVATE_STORE_ROWS * 3);
            Some(5)
        }
        GameRequest::PrivateStoreListBuy {
            rows_flat: Some(v),
        } => {
            assert!(v.len() <= MAX_PRIVATE_STORE_ROWS * 4);
            Some(6)
        }
        GameRequest::PrivateStoreSell {
            parsed: Some((_, v)),
        } => {
            assert!(v.len() <= MAX_PRIVATE_STORE_ROWS * 4);
            Some(7)
        }
        GameRequest::RecipeShopListSet {
            pairs_flat: Some(v),
        } => {
            assert!(v.len() <= MAX_RECIPE_SHOP_ENTRIES * 2);
            Some(8)
        }
        GameRequest::MacroMake(Some(m)) => {
            assert!(m.commands.len() <= MAX_MACRO_COMMANDS);
            Some(9)
        }
        _ => None,
    }
}

#[test]
fn bolero_tcp_stream_framer_arbitrary_chunking_up_to_64kb() {
    // 1. Paired positive + negative boundary controls at exact MAX_PAYLOAD (65_533 B) and 65_534 B.
    let exact_max = vec![0x5a_u8; MAX_PAYLOAD];
    assert!(fits_frame(&exact_max));
    let framed_max = frame_packet(&exact_max).expect("exact MAX_PAYLOAD must frame");
    assert_eq!(framed_max.len(), MAX_PAYLOAD + HEADER_SIZE);
    assert_eq!(unframe_body(&framed_max).expect("valid max frame"), &exact_max[..]);

    let over_max = vec![0x5a_u8; MAX_PAYLOAD + 1];
    assert!(!fits_frame(&over_max));
    assert!(
        frame_packet(&over_max).is_none(),
        "payload exceeding MAX_PAYLOAD must be rejected cleanly"
    );

    // 2. Multi-frame compaction control (`read_pos >= 4096` branch in `TcpStreamFramer::push_chunk`)
    //    using a >255-byte chunk step (`337` B) across 3 concatenated framed 4,096-byte payloads.
    let mut compaction_framer = TcpStreamFramer::new();
    let frame_a = expand_decoupled_payload(&[0x11, 0x22, 0x33], 4_096);
    let frame_b = expand_decoupled_payload(&[0x44, 0x55, 0x66], 4_096);
    let frame_c = expand_decoupled_payload(&[0x77, 0x88, 0x99], 4_096);
    let mut coalesced = Vec::new();
    coalesced.extend_from_slice(&frame_packet(&frame_a).expect("frame_a"));
    coalesced.extend_from_slice(&frame_packet(&frame_b).expect("frame_b"));
    coalesced.extend_from_slice(&frame_packet(&frame_c).expect("frame_c"));
    let mut reassembled = Vec::new();
    for chunk in coalesced.chunks(337) {
        compaction_framer
            .push_chunk(chunk, &mut reassembled)
            .expect("multi-frame compaction chunks must succeed");
    }
    assert_eq!(compaction_framer.pending_bytes(), 0);
    assert_eq!(reassembled.len(), 3);
    assert_eq!(unframe_body(&reassembled[0]), Ok(&frame_a[..]));
    assert_eq!(unframe_body(&reassembled[1]), Ok(&frame_b[..]));
    assert_eq!(unframe_body(&reassembled[2]), Ok(&frame_c[..]));

    // 3. Malformed `< HEADER_SIZE` declared frame headers (`0` and `1`) reset pending buffer cleanly.
    for bad_declared in [0u8, 1u8] {
        let mut bad_framer = TcpStreamFramer::new();
        let mut bad_out = Vec::new();
        assert_eq!(
            bad_framer.push_chunk(&[bad_declared, 0x00, 0xaa], &mut bad_out),
            Err(u16::from(bad_declared))
        );
        assert_eq!(bad_framer.pending_bytes(), 0);
        assert!(bad_out.is_empty());
    }

    // 4. Decoupled multi-frame bolero sweep (safe under single-seed corpus replay):
    //    `seed[0..2]` selects payload length (`0..=65_533`), `seed[2..4]` selects `chunk_step`
    //    (`1..=1024`), `seed[4]` selects consecutive frame count (`1..=3`), and `seed[5..]` seeds body.
    bolero::check!().with_iterations(384).for_each(|seed: &[u8]| {
        let len_raw = u16::from_le_bytes([
            seed.first().copied().unwrap_or(0),
            seed.get(1).copied().unwrap_or(0),
        ]) as usize;
        let step_raw = u16::from_le_bytes([
            seed.get(2).copied().unwrap_or(7),
            seed.get(3).copied().unwrap_or(1),
        ]) as usize;
        let desired_len = len_raw % (MAX_PAYLOAD + 1);
        let chunk_step = (step_raw % 1024) + 1;
        let frame_count = (usize::from(seed.get(4).copied().unwrap_or(1)) % 3) + 1;
        let body_seed = seed.get(5..).unwrap_or(&[]);

        let mut stream_bytes = Vec::new();
        let mut expected_payloads = Vec::with_capacity(frame_count);
        for idx in 0..frame_count {
            let sub_len = if idx == 0 {
                desired_len
            } else {
                (desired_len / (idx + 1)).min(8_192)
            };
            let mut tagged_seed = Vec::with_capacity(body_seed.len() + 1);
            tagged_seed.push(u8::try_from(idx).unwrap_or(0));
            tagged_seed.extend_from_slice(body_seed);
            let payload = expand_decoupled_payload(&tagged_seed, sub_len);
            stream_bytes.extend_from_slice(&frame_packet(&payload).expect("bounded payload fits"));
            expected_payloads.push(payload);
        }

        let mut framer = TcpStreamFramer::new();
        let mut out = Vec::new();
        for chunk in stream_bytes.chunks(chunk_step) {
            framer
                .push_chunk(chunk, &mut out)
                .expect("well-formed frame chunks must never fail");
        }
        assert_eq!(framer.pending_bytes(), 0);
        assert_eq!(out.len(), expected_payloads.len());
        for (got, expected) in out.iter().zip(expected_payloads.iter()) {
            assert_eq!(unframe_body(got), Ok(&expected[..]));
        }
    });
}

#[test]
fn bolero_decode_game_request_full_opcode_space_no_panic_and_caps() {
    // 1. Positive control: valid `Action` (0x04) decodes exact coordinates and action flag.
    let mut valid_action = PacketWriter::with_capacity(0x04, 20);
    valid_action
        .write_d(268_435_457)
        .write_d(83_400)
        .write_d(147_900)
        .write_d(-3_400)
        .write_c(1);
    let action_bytes = valid_action.finish(false);
    assert_eq!(
        decode_game_request(&action_bytes[..18]).expect("valid Action packet"),
        GameRequest::Action {
            id: 268_435_457,
            loc_x: 83_400,
            loc_y: 147_900,
            loc_z: -3_400,
            action_id: 1,
        }
    );

    // 2. Negative control: empty frame returns Err, and every opcode `0x00..=0xff` is panic-free
    //    across minimal 1-byte and 5-byte probes.
    assert!(decode_game_request(&[]).is_err());
    for op in 0u8..=u8::MAX {
        let _ = decode_game_request(&[op]);
        let _ = decode_game_request(&[op, 0, 0, 0, 0]);
    }

    // 3. Exact `MAX` (accepted `Some`) vs `MAX + 1` (rejected `None`) boundary controls across ALL
    //    10 variable-length capped request decoders so zero cap assertions are vacuous.
    let cap_specs: [(u8, usize, usize); 10] = [
        (0, MAX_INVENTORY_CAPACITY, MAX_INVENTORY_CAPACITY * 3),
        (1, MAX_INVENTORY_CAPACITY, MAX_INVENTORY_CAPACITY * 2),
        (2, MAX_WAREHOUSE_LINES, MAX_WAREHOUSE_LINES * 2),
        (3, MAX_WAREHOUSE_LINES, MAX_WAREHOUSE_LINES * 2),
        (4, MAX_PRIVATE_STORE_ROWS, MAX_PRIVATE_STORE_ROWS * 3),
        (5, MAX_PRIVATE_STORE_ROWS, MAX_PRIVATE_STORE_ROWS * 3),
        (6, MAX_PRIVATE_STORE_ROWS, MAX_PRIVATE_STORE_ROWS * 4),
        (7, MAX_PRIVATE_STORE_ROWS, MAX_PRIVATE_STORE_ROWS * 4),
        (8, MAX_RECIPE_SHOP_ENTRIES, MAX_RECIPE_SHOP_ENTRIES * 2),
        (9, MAX_MACRO_COMMANDS, MAX_MACRO_COMMANDS),
    ];
    let mut hit_mask = 0u16;
    for (kind, max_cap, expected_flat_len) in cap_specs {
        let at_cap_pkt = build_variable_count_request(kind, max_cap, 1_000);
        let decoded_ok = decode_game_request(&at_cap_pkt).expect("exact MAX cap packet must decode");
        let matched_kind =
            assert_decoded_request_within_caps(&decoded_ok).expect("MAX cap must yield Some(...)");
        assert_eq!(matched_kind, kind);
        hit_mask |= 1u16 << kind;

        // Verify exact flat collection length at MAX boundary.
        match &decoded_ok {
            GameRequest::Sell {
                items_flat: Some(v),
            }
            | GameRequest::WarehouseDeposit {
                pairs_flat: Some(v),
            }
            | GameRequest::WarehouseWithdraw {
                pairs_flat: Some(v),
            }
            | GameRequest::PrivateStoreListBuy { rows_flat: Some(v) }
            | GameRequest::RecipeShopListSet {
                pairs_flat: Some(v),
            } => assert_eq!(v.len(), expected_flat_len),
            GameRequest::Purchase(Some(p)) => assert_eq!(p.items_flat.len(), expected_flat_len),
            GameRequest::PrivateStoreListSell {
                parsed: Some((_, v)),
            } => assert_eq!(v.len(), expected_flat_len),
            GameRequest::PrivateStoreBuy {
                parsed: Some((_, v)),
            }
            | GameRequest::PrivateStoreSell {
                parsed: Some((_, v)),
            } => assert_eq!(v.len(), expected_flat_len),
            GameRequest::MacroMake(Some(m)) => assert_eq!(m.commands.len(), expected_flat_len),
            other => panic!("unexpected MAX-cap variant: {other:?}"),
        }

        // Paired over-cap (`MAX + 1` -> `None`) and negative signed count (`-1` -> `None` for the
        // 9 `i32`-count decoders; `255` -> `None` for unsigned-`u8` `MacroMake`) controls, plus
        // `count == 0` (`None` for 1-based `Sell`/`Purchase`/`PrivateStoreBuy`/`PrivateStoreSell`,
        // `Some(empty)` for 0-based list setters).
        let over_cap_pkt = build_variable_count_request(kind, max_cap + 1, 1_000);
        let decoded_over =
            decode_game_request(&over_cap_pkt).expect("MAX + 1 packet must reject gracefully");
        assert_eq!(
            assert_decoded_request_within_caps(&decoded_over),
            None,
            "kind {kind} at MAX + 1 ({}) must reject inner payload as None",
            max_cap + 1
        );

        let mut neg_or_u8max_pkt = build_variable_count_request(kind, 1, 1_000);
        let count_hi_offset = match kind {
            0 | 1 | 4 | 5 | 7 => 8,
            2 | 3 | 6 | 8 => 4,
            _ => 18, // MacroMake unsigned `u8` `count(C)`: op(1)+id(4)+3*"X\0"(12)+icon(1) = 18
        };
        neg_or_u8max_pkt[count_hi_offset] = 0xff;
        let decoded_neg = decode_game_request(&neg_or_u8max_pkt)
            .expect("negative i32 count / u8::MAX macro count must reject gracefully");
        assert_eq!(
            assert_decoded_request_within_caps(&decoded_neg),
            None,
            "kind {kind} with negative/0xff count byte at offset {count_hi_offset} must yield None"
        );

        let zero_pkt = build_variable_count_request(kind, 0, 1_000);
        let decoded_zero = decode_game_request(&zero_pkt).expect("count == 0 packet must decode");
        let zero_requires_at_least_one = matches!(kind, 0 | 1 | 5 | 7);
        if zero_requires_at_least_one {
            assert_eq!(
                assert_decoded_request_within_caps(&decoded_zero),
                None,
                "1-based decoder kind {kind} must reject count == 0 as None"
            );
        } else {
            assert_eq!(
                assert_decoded_request_within_caps(&decoded_zero),
                Some(kind),
                "0-based list setter kind {kind} must accept count == 0 as Some(empty)"
            );
        }
    }
    assert_eq!(hit_mask, (1u16 << 10) - 1, "all 10 variable-length cap arms must execute");

    // 4. Dual-mode bolero fuzzing: even iterations synthesize structured variable-length requests
    //    (exercising arbitrary counts 0..=160 and truncation/padding/count-sign mutations across all
    //    10 capped decoders); odd iterations fuzz raw decoupled 64-KB payloads across all opcodes.
    bolero::check!().with_iterations(1024).for_each(|seed: &[u8]| {
        let mode = seed.first().copied().unwrap_or(0);
        let mut forced_invalid_count = false;
        let buf = if mode & 1 == 0 {
            let kind = seed.get(1).copied().unwrap_or(0) % 10;
            let count = usize::from(seed.get(2).copied().unwrap_or(1)) % 161;
            let fill = i32::from(seed.get(3).copied().unwrap_or(7));
            let mut pkt = build_variable_count_request(kind, count, fill);
            if let Some(&mut_flag) = seed.get(4) {
                match mut_flag % 4 {
                    0 => {} // intact well-formed packet
                    1 => {
                        pkt.pop(); // 1-byte truncation
                    }
                    2 => {
                        pkt.push(mut_flag); // 1-byte trailing garbage
                    }
                    _ => {
                        // Corrupt the high byte of signed `count_raw` (`| 0x80` -> negative `i32`),
                        // or for MacroMake (`kind == 9`) corrupt unsigned `count(C)` at byte 18
                        // (`op(1) + id(4) + 3 * "X\0"(12) + icon(1) = 18`, `| 0x80` -> `128..=255 > 12`).
                        let count_hi_idx = match kind {
                            0 | 1 | 4 | 5 | 7 => 8,
                            2 | 3 | 6 | 8 => 4,
                            _ => 18,
                        };
                        pkt[count_hi_idx] |= mut_flag | 0x80;
                        forced_invalid_count = true;
                    }
                }
            }
            pkt
        } else {
            let desired_len = u16::from_le_bytes([
                seed.get(1).copied().unwrap_or(0),
                seed.get(2).copied().unwrap_or(0),
            ]) as usize
                % (MAX_PAYLOAD + 1);
            expand_decoupled_payload(seed.get(3..).unwrap_or(&[]), desired_len)
        };

        if let Ok(req) = decode_game_request(&buf) {
            let matched = assert_decoded_request_within_caps(&req);
            if forced_invalid_count {
                assert_eq!(
                    matched, None,
                    "negative i32 count_raw or MacroMake count >= 128 must always reject as None"
                );
            }
        }
    });
}

#[test]
fn bolero_c4_xor_cipher_rolling_key_sequence_roundtrip() {
    let default_key = [0x94, 0x35, 0x00, 0x00, 0xa1, 0x6c, 0x54, 0x87];

    // 1. Negative/passthrough control: disabled cipher leaves bytes untouched.
    let mut plain_disabled = vec![0x04, 0x11, 0x22, 0x33];
    let mut disabled = C4XorCipher::new(default_key);
    disabled.encrypt_in_place(&mut plain_disabled);
    assert_eq!(plain_disabled, vec![0x04, 0x11, 0x22, 0x33]);

    // 2. Positive control: enabled cipher transforms ciphertext (`wire != original`) and roundtrips.
    let plain_enabled = vec![0x04, 0x11, 0x22, 0x33, 0x44];
    let mut wire_enabled = plain_enabled.clone();
    let mut enc = C4XorCipher::new(default_key);
    let mut dec = C4XorCipher::new(default_key);
    enc.enable();
    dec.enable();
    enc.encrypt_in_place(&mut wire_enabled);
    assert_ne!(
        wire_enabled, plain_enabled,
        "enabled C4XorCipher must transform plaintext"
    );
    dec.decrypt_in_place(&mut wire_enabled);
    assert_eq!(wire_enabled, plain_enabled);

    // 3. Explicit 32-bit rolling key counter wraparound past `u32::MAX` (`0xffff_fffd + 6 -> 3`).
    let wrap_key = [0xfd, 0xff, 0xff, 0xff, 0xa1, 0x6c, 0x54, 0x87];
    let mut wrap_tx = C4XorCipher::new(wrap_key);
    let mut wrap_rx = C4XorCipher::new(wrap_key);
    wrap_tx.enable();
    wrap_rx.enable();
    for pkt_len in [6usize, 9usize] {
        let orig = expand_decoupled_payload(&[0x15, 0x88, 0xaa], pkt_len);
        let mut buf = orig.clone();
        wrap_tx.encrypt_in_place(&mut buf);
        assert_ne!(buf, orig, "ciphertext must differ across u32::MAX key wraparound");
        wrap_rx.decrypt_in_place(&mut buf);
        assert_eq!(buf, orig);
    }

    // 4. Bolero fuzzing with arbitrary 8-byte initial keys and multi-packet rolling-counter streams.
    bolero::check!().with_iterations(256).for_each(|seed: &[u8]| {
        if seed.is_empty() {
            return;
        }
        let mut key = default_key;
        for (dst, &src) in key.iter_mut().zip(seed.iter().take(8)) {
            *dst = src;
        }
        let body = match seed.get(8..) {
            Some(rest) if !rest.is_empty() => rest,
            _ => seed,
        };

        let mut sender = C4XorCipher::new(key);
        let mut receiver = C4XorCipher::new(key);
        sender.enable();
        receiver.enable();

        let mut key_counter = u32::from_le_bytes([key[0], key[1], key[2], key[3]]);
        for part in body.chunks(17).take(8) {
            let hi = part.get(1).copied().unwrap_or(part[0]);
            let desired_len = (u16::from_le_bytes([part[0], hi]) as usize) % (MAX_PAYLOAD + 1);
            let original = expand_decoupled_payload(part.get(2..).unwrap_or(part), desired_len);
            let mut wire = original.clone();
            let current_key_b0 = (key_counter & 0xff) as u8;

            sender.encrypt_in_place(&mut wire);
            // Mathematical invariant: `wire[0] = original[0] ^ current_key_b0`, so whenever
            // `current_key_b0 != 0` and `!original.is_empty()`, byte 0 MUST differ unconditionally.
            if !original.is_empty() && current_key_b0 != 0 {
                assert_ne!(wire[0], original[0], "byte 0 must transform when key[0] != 0");
                assert_ne!(wire, original);
            }
            receiver.decrypt_in_place(&mut wire);
            assert_eq!(wire, original);
            key_counter = key_counter.wrapping_add(u32::try_from(original.len()).unwrap_or(0));
        }
    });
}

#[test]
fn insta_encoder_wire_layout_regression_locks_and_shift_detection() {
    // Regression-lock snapshots over `l2-c4-protocol` response encoders (`auth` + `economy_responses`)
    // paired with explicit `PacketReader` field-offset verification (note: these snapshots lock Rust
    // encoder byte layouts against unintended width/order drift, not external C4 conformance vectors).
    let login_ok = encode_login_success(0x1234_5678, 0x0abc_def0);
    let server_list = encode_server_list(1, [127, 0, 0, 1], 7777, 1, 1500);

    // Verify LoginOk & ServerList header fields at their wire offsets via PacketReader.
    assert_eq!(login_ok[0], 0x03);
    let mut r_login = PacketReader::new(&login_ok);
    assert_eq!(r_login.read_d().expect("login_ok1"), 0x1234_5678);
    assert_eq!(r_login.read_d().expect("login_ok2"), 0x0abc_def0);

    assert_eq!(server_list[0], 0x04);
    let mut r_srv = PacketReader::new(&server_list);
    assert_eq!(r_srv.read_c().expect("server count"), 1);
    assert_eq!(r_srv.read_c().expect("reserved/last_server"), 0);
    assert_eq!(r_srv.read_c().expect("server id"), 1);
    assert_eq!(r_srv.read_b(4).expect("ipv4"), &[127, 0, 0, 1]);
    assert_eq!(r_srv.read_d().expect("port"), 7777);

    // GameServer ItemList (0x1b) & Trade packets (0x1e, 0x20)
    // Stride 8: [class1, id, self_id, amount, class2, equipped, body_part, enchant]
    let item_rows = [
        4.0, 268_435_500.0, 57.0, 125_000.0, 3.0, 0.0, 0.0, 0.0, // Adena stack
        0.0, 268_435_501.0, 7575.0, 1.0, 0.0, 1.0, 16384.0, 4.0, // +4 Draconic Bow equipped
    ];
    let items_list = encode_items_list(false, &item_rows);
    assert_eq!(items_list[0], 0x1b);
    let mut r_items = PacketReader::new(&items_list);
    assert_eq!(r_items.read_h().expect("window flag"), 0);
    assert_eq!(r_items.read_h().expect("item count"), 2);

    // Stride 7: [class1, id, self_id, amount, class2, body_part, enchant]
    let trade_line: [f64; TRADE_ITEM_F64_STRIDE] =
        [0.0, 268_435_501.0, 7575.0, 1.0, 0.0, 16384.0, 4.0];
    let trade_start = encode_trade_start(268_435_458, &trade_line);
    assert_eq!(trade_start[0], 0x1e);
    let mut r_ts = PacketReader::new(&trade_start);
    assert_eq!(r_ts.read_d().expect("partner_id"), 268_435_458);
    assert_eq!(r_ts.read_h().expect("tradable count"), 1);

    let trade_own_add = encode_trade_own_add(&trade_line);
    assert_eq!(trade_own_add[0], 0x20);
    let mut r_toa = PacketReader::new(&trade_own_add);
    assert_eq!(r_toa.read_h().expect("added count"), 1);

    let combined_dump = [
        disassemble_c4_wire("LoginOk(0x03)", &login_ok),
        disassemble_c4_wire("ServerList(0x04)", &server_list),
        disassemble_c4_wire("ItemList(0x1b)", &items_list),
        disassemble_c4_wire("TradeStart(0x1e)", &trade_start),
        disassemble_c4_wire("TradeOwnAdd(0x20)", &trade_own_add),
    ]
    .join("\n");

    insta::assert_snapshot!("encoder_wire_layout_regression_locks", combined_dump);

    // Paired negative control: a 2-byte `write_h` vs `write_d` regression mid-packet MUST alter the disassembly.
    let mut good_w = PacketWriter::with_capacity(0x20, 24);
    good_w
        .write_h(1)
        .write_d(268_435_501)
        .write_d(7575)
        .write_s("HeadlessChar1");
    let mut shifted_w = PacketWriter::with_capacity(0x20, 24);
    shifted_w
        .write_h(1)
        .write_d(268_435_501)
        .write_h(7575)
        .write_s("HeadlessChar1");
    assert_ne!(
        disassemble_c4_wire("probe", &good_w.finish(false)),
        disassemble_c4_wire("probe", &shifted_w.finish(false)),
        "wire disassembly must detect mid-packet 2-byte width drift"
    );
}
