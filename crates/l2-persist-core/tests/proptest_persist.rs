#![forbid(unsafe_code)]

//! Property-based fuzzing suite for `l2-persist-core`.
//!
//! Covers:
//! 1. Raw, magic-prefixed, and structure-aware valid-CRC forged envelopes punching deep into
//!    `parse_wal_stream`, `parse_hot_wal_stream`, `decode_bot_chunk`,
//!    `decode_streaming_snapshot_v2`, and `parse_world_token_bytes` (0 panics, 0 OOM, 0 overflows).
//! 2. Roundtrip, torn-tail truncation (arbitrary byte cut simulating `SIGKILL`), and single-bit
//!    CRC32 corruption detection for bot WAL (`WalBatch`), hot character WAL (`HotWalFrame` across
//!    all 14 `HotCharacterFields` bitmask combinations), and streaming V2 snapshots (both full and
//!    multi-chunk partial deltas).
//! 3. `encode_world_token_bytes` / `parse_world_token_bytes` arbitrary/multibyte UTF-8 roundtrip,
//!    boundary checks (`0` / `256` / `257` bytes), single-bit flip rejection, and exact oracle.
//! 4. Exact adena conservation invariant across random `WalOp::TransferAdena` sequences (including
//!    `MAX_ADENA` saturation rejection and cross-chunk `ChunkedCowState` transfers).
//!
//! Default case count is `proptest`'s 256 (`< 1s` in CI); set `PROPTEST_CASES=100000` for
//! long-running fuzz sweeps.

use std::sync::Arc;

use l2_persist_core::{
    apply_wal_op, crc32_hash, decode_bot_chunk, decode_streaming_snapshot_v2, encode_bot_chunk,
    encode_hot_wal_frame, encode_streaming_snapshot_v2_bytes, encode_wal_frame,
    encode_world_token_bytes, parse_hot_wal_stream, parse_wal_stream, parse_world_token_bytes,
    BotChunk, BotPersistRecord, ChunkedCowState, FieldFloat, FieldInt, HotCharacterFields,
    HotWalFrame, HotWalOp, WalBatch, WalOp, ADENA_ITEM_ID, CHUNK_SIZE, FIELD_ALL_MASK, FIELD_EXP,
    FIELD_HEAD, FIELD_HP, FIELD_KARMA, FIELD_LEVEL, FIELD_LOC_X, FIELD_LOC_Y, FIELD_LOC_Z,
    FIELD_MAX_HP, FIELD_MAX_MP, FIELD_MP, FIELD_PK, FIELD_PVP, FIELD_SP, HOT_WAL_MAGIC,
    HOT_WAL_SCHEMA_V1, MAX_INVENTORY_SLOTS, MAX_OPS_PER_BATCH, MAX_WORLD_TOKEN_BYTES, SCHEMA_V2,
    STREAM_SNAP_END, STREAM_SNAP_MAGIC, WAL_MAGIC, WORLD_TOKEN_MAGIC, WORLD_TOKEN_VERSION,
};
use proptest::prelude::*;

fn fuzz_config() -> ProptestConfig {
    ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

fn arb_wal_op() -> impl Strategy<Value = WalOp> {
    prop_oneof![
        (0u32..8, 0u32..8, 0u64..100_000).prop_map(|(from_bot_id, to_bot_id, amount)| {
            WalOp::TransferAdena {
                from_bot_id,
                to_bot_id,
                amount,
            }
        }),
        (
            0u32..8,
            0.0f32..5000.0,
            0.0f32..5000.0,
            any::<i32>(),
            any::<i32>(),
            any::<i32>(),
            any::<u32>(),
            any::<u16>()
        )
            .prop_map(|(bot_id, hp, mp, x, y, z, deaths, spot_id)| {
                WalOp::UpdateVitals {
                    bot_id,
                    hp,
                    mp,
                    x,
                    y,
                    z,
                    deaths,
                    spot_id,
                }
            }),
        (0u32..8, any::<u16>(), 1u16..=80, any::<u64>(), any::<u64>()).prop_map(
            |(bot_id, class_id, level, exp, sp)| WalOp::SetProgress {
                bot_id,
                class_id,
                level,
                exp,
                sp,
            }
        ),
        (0u32..8, 1u32..1000, 0u64..50_000).prop_map(|(bot_id, item_id, count)| WalOp::SetItem {
            bot_id,
            item_id,
            count,
        }),
    ]
}

fn arb_hot_wal_op() -> impl Strategy<Value = HotWalOp> {
    let ints_a = (
        any::<i64>(),
        any::<i64>(),
        any::<i64>(),
        any::<i64>(),
        any::<i64>(),
    );
    let ints_b = (
        any::<i64>(),
        any::<i64>(),
        any::<i64>(),
        any::<i64>(),
        any::<i64>(),
    );
    let floats = (
        -1e6f64..1e6f64,
        0.0f64..1e6f64,
        -1e6f64..1e6f64,
        0.0f64..1e6f64,
    );
    prop_oneof![
        (1i64..1000, 1u16..=FIELD_ALL_MASK, ints_a, ints_b, floats).prop_map(
            |(
                character_id,
                mask,
                (level, exp, sp, loc_x, loc_y),
                (loc_z, head, pvp, pk, karma),
                (hp, max_hp, mp, max_mp),
            )| {
                let fields = HotCharacterFields {
                    level: ((mask & FIELD_LEVEL) != 0).then_some(FieldInt::Valid(level)),
                    exp: ((mask & FIELD_EXP) != 0).then_some(FieldInt::Valid(exp)),
                    sp: ((mask & FIELD_SP) != 0).then_some(FieldInt::Valid(sp)),
                    hp: ((mask & FIELD_HP) != 0).then_some(FieldFloat::Valid(hp)),
                    max_hp: ((mask & FIELD_MAX_HP) != 0).then_some(FieldFloat::Valid(max_hp)),
                    mp: ((mask & FIELD_MP) != 0).then_some(FieldFloat::Valid(mp)),
                    max_mp: ((mask & FIELD_MAX_MP) != 0).then_some(FieldFloat::Valid(max_mp)),
                    loc_x: ((mask & FIELD_LOC_X) != 0).then_some(FieldInt::Valid(loc_x)),
                    loc_y: ((mask & FIELD_LOC_Y) != 0).then_some(FieldInt::Valid(loc_y)),
                    loc_z: ((mask & FIELD_LOC_Z) != 0).then_some(FieldInt::Valid(loc_z)),
                    head: ((mask & FIELD_HEAD) != 0).then_some(FieldInt::Valid(head)),
                    pvp: ((mask & FIELD_PVP) != 0).then_some(FieldInt::Valid(pvp)),
                    pk: ((mask & FIELD_PK) != 0).then_some(FieldInt::Valid(pk)),
                    karma: ((mask & FIELD_KARMA) != 0).then_some(FieldInt::Valid(karma)),
                };
                HotWalOp::CharacterPatch {
                    character_id,
                    fields: Box::new(fields),
                }
            }
        ),
        (1i64..1000, 1i64..100_000, any::<i64>()).prop_map(
            |(character_id, item_id, amount)| HotWalOp::ItemAmount {
                character_id,
                item_id,
                amount,
            }
        ),
    ]
}

fn arb_adena_balance() -> impl Strategy<Value = u64> {
    prop_oneof![
        0u64..100_000,
        (l2_economy_verified::MAX_ADENA - 50_000)..=l2_economy_verified::MAX_ADENA,
    ]
}

fn arb_utf8_token() -> impl Strategy<Value = String> {
    prop::collection::vec(any::<char>(), 1..=80).prop_map(|chars| {
        let mut s = String::new();
        for ch in chars {
            if s.len() + ch.len_utf8() > MAX_WORLD_TOKEN_BYTES {
                break;
            }
            s.push(ch);
        }
        if s.is_empty() {
            s.push('a');
        }
        s
    })
}

proptest! {
    #![proptest_config(fuzz_config())]

    #[test]
    fn fuzz_arbitrary_bytes_in_persist_decoders_never_panic(
        raw in prop::collection::vec(any::<u8>(), 0..=512),
        max_chunk_bots in prop_oneof![0usize..=64, Just(256), Just(usize::MAX)],
        forged_op_count in prop_oneof![0u32..=8, Just(MAX_OPS_PER_BATCH as u32 + 1)],
        forged_hot_mask in 0u16..=u16::MAX,
        forged_snap_flags in prop_oneof![Just(0u32), Just(1u32), Just(2u32)],
        forged_total_bots in 1u32..=1024,
        forged_chunk_count in 1u32..=4,
    ) {
        // 1. Raw arbitrary bytes against every binary parser in l2-persist-core.
        let (batches, valid_bytes, truncated) = parse_wal_stream(&raw);
        prop_assert!(valid_bytes <= raw.len());
        if batches.is_empty() && !raw.is_empty() {
            prop_assert!(truncated || valid_bytes == 0);
        }

        let (hot_frames, hot_valid_bytes, _hot_trunc) = parse_hot_wal_stream(&raw);
        prop_assert!(hot_valid_bytes <= raw.len());
        let _ = hot_frames;

        let _ = decode_bot_chunk(&raw, max_chunk_bots);
        let _ = decode_streaming_snapshot_v2(&raw);

        // 2. Magic-prefixed corrupt buffers exercise length/CRC rejection paths.
        let mut wal_prefixed = Vec::with_capacity(raw.len() + 4);
        wal_prefixed.extend_from_slice(&WAL_MAGIC);
        wal_prefixed.extend_from_slice(&raw);
        let (_, wal_valid, _) = parse_wal_stream(&wal_prefixed);
        prop_assert!(wal_valid <= wal_prefixed.len());

        let mut hot_prefixed = Vec::with_capacity(raw.len() + 4);
        hot_prefixed.extend_from_slice(&HOT_WAL_MAGIC);
        hot_prefixed.extend_from_slice(&raw);
        let (_, hot_valid, _) = parse_hot_wal_stream(&hot_prefixed);
        prop_assert!(hot_valid <= hot_prefixed.len());

        // 3. Structure-aware valid-CRC forged envelopes with realistic small inner counts so
        //    the fuzzer punches past CRC32 AND header bounds directly into inner decode loops:

        // 3a) WAL frame with valid header, matching seq, small op_count & valid CRC32.
        let mut wal_payload = Vec::with_capacity(20 + raw.len());
        wal_payload.extend_from_slice(&1u64.to_le_bytes()); // seq
        wal_payload.extend_from_slice(&42u64.to_le_bytes()); // tick
        wal_payload.extend_from_slice(&forged_op_count.to_le_bytes());
        wal_payload.extend_from_slice(&raw);
        let mut forged_wal = Vec::with_capacity(20 + wal_payload.len());
        forged_wal.extend_from_slice(&WAL_MAGIC);
        forged_wal.extend_from_slice(&1u64.to_le_bytes());
        forged_wal.extend_from_slice(&(wal_payload.len() as u32).to_le_bytes());
        forged_wal.extend_from_slice(&crc32_hash(&wal_payload).to_le_bytes());
        forged_wal.extend_from_slice(&wal_payload);
        let (_, v_bytes, _) = parse_wal_stream(&forged_wal);
        prop_assert!(v_bytes <= forged_wal.len());

        // 3b) Hot WAL frame with valid header, nonzero seq, small op_count, CharacterPatch header
        //     (hitting arbitrary bitmasks and non-finite float rejection) & valid CRC32.
        let mut hot_body = Vec::with_capacity(24 + raw.len());
        hot_body.extend_from_slice(&1u64.to_le_bytes()); // nonzero seq
        hot_body.extend_from_slice(&(forged_op_count.min(4)).to_le_bytes());
        hot_body.push(1u8); // OP_TAG_CHARACTER_PATCH
        hot_body.extend_from_slice(&1i64.to_le_bytes()); // valid character_id > 0
        hot_body.extend_from_slice(&forged_hot_mask.to_le_bytes());
        hot_body.extend_from_slice(&raw);
        let mut forged_hot = Vec::with_capacity(12 + hot_body.len() + 4);
        forged_hot.extend_from_slice(&HOT_WAL_MAGIC);
        forged_hot.extend_from_slice(&HOT_WAL_SCHEMA_V1.to_le_bytes());
        forged_hot.extend_from_slice(&0u16.to_le_bytes());
        forged_hot.extend_from_slice(&(hot_body.len() as u32).to_le_bytes());
        forged_hot.extend_from_slice(&hot_body);
        let hot_crc = crc32_hash(&forged_hot);
        forged_hot.extend_from_slice(&hot_crc.to_le_bytes());
        let (_, hv_bytes, _) = parse_hot_wal_stream(&forged_hot);
        prop_assert!(hv_bytes <= forged_hot.len());

        // 3c) BotChunk with small bot count (1..=4) entering `decode_bot_record` deeply.
        let mut forged_chunk = Vec::with_capacity(8 + raw.len());
        forged_chunk.extend_from_slice(&0u32.to_le_bytes());
        forged_chunk.extend_from_slice(&forged_chunk_count.to_le_bytes());
        forged_chunk.extend_from_slice(&raw);
        let _ = decode_bot_chunk(&forged_chunk, max_chunk_bots.max(8));

        // 3d) Streaming V2 snapshot with valid 36-byte header (valid total_bots & matching
        //     num_chunks for full/delta), length-prefixed forged chunk bytes, END2 & valid CRC32.
        let expected_full_chunks = (forged_total_bots as usize).div_ceil(CHUNK_SIZE) as u32;
        let num_chunks = if (forged_snap_flags & 1) == 0 {
            expected_full_chunks
        } else {
            forged_chunk_count.min(expected_full_chunks).max(1)
        };
        let mut forged_snap = Vec::with_capacity(36 + (num_chunks as usize) * (4 + raw.len()) + 8);
        forged_snap.extend_from_slice(&STREAM_SNAP_MAGIC);
        forged_snap.extend_from_slice(&SCHEMA_V2.to_le_bytes());
        forged_snap.extend_from_slice(&forged_snap_flags.to_le_bytes());
        forged_snap.extend_from_slice(&10u64.to_le_bytes()); // snapshot_seq
        forged_snap.extend_from_slice(&5u64.to_le_bytes()); // base_seq
        forged_snap.extend_from_slice(&forged_total_bots.to_le_bytes());
        forged_snap.extend_from_slice(&num_chunks.to_le_bytes());
        for _ in 0..num_chunks {
            forged_snap.extend_from_slice(&(forged_chunk.len() as u32).to_le_bytes());
            forged_snap.extend_from_slice(&forged_chunk);
        }
        let snap_crc = crc32_hash(&forged_snap);
        forged_snap.extend_from_slice(&STREAM_SNAP_END);
        forged_snap.extend_from_slice(&snap_crc.to_le_bytes());
        let snap_res = decode_streaming_snapshot_v2(&forged_snap);
        if (forged_snap_flags & !1) != 0 {
            prop_assert_eq!(snap_res.unwrap_err(), "stream_snap_bad_flags");
        }

        // 3e) World token with valid magic, version, length & CRC32 -> exact UTF-8/bounds oracle.
        let mut forged_tok = Vec::with_capacity(8 + raw.len() + 4);
        forged_tok.extend_from_slice(&WORLD_TOKEN_MAGIC);
        forged_tok.extend_from_slice(&WORLD_TOKEN_VERSION.to_le_bytes());
        forged_tok.extend_from_slice(&(raw.len() as u16).to_le_bytes());
        forged_tok.extend_from_slice(&raw);
        let tok_crc = crc32_hash(&forged_tok);
        forged_tok.extend_from_slice(&tok_crc.to_le_bytes());
        let expected_tok = if (1..=MAX_WORLD_TOKEN_BYTES).contains(&raw.len()) {
            std::str::from_utf8(&raw).ok()
        } else {
            None
        };
        let parsed_tok = parse_world_token_bytes(&forged_tok);
        prop_assert_eq!(parsed_tok.as_deref(), expected_tok);
    }

    #[test]
    fn fuzz_wal_batch_roundtrip_torn_tail_and_bitflip_detection(
        batches in prop::collection::vec(
            (1u64..10_000, 0u64..100_000, prop::collection::vec(arb_wal_op(), 0..=8)),
            1..=5,
        ),
        cut_ratio in 0u16..=1000,
        flip_pos_seed in any::<usize>(),
        flip_bit in 0u8..8,
    ) {
        let mut encoded_frames = Vec::with_capacity(batches.len());
        let mut stream = Vec::new();
        let mut boundaries = Vec::with_capacity(batches.len());
        let mut typed_batches = Vec::with_capacity(batches.len());

        for (seq, tick, ops) in batches {
            let batch = WalBatch { seq, tick, ops };
            let frame = encode_wal_frame(&batch).unwrap();
            stream.extend_from_slice(&frame);
            boundaries.push(stream.len());
            encoded_frames.push(frame);
            typed_batches.push(batch);
        }

        // 1. Clean stream roundtrips 100% faithfully with truncated=false.
        let (decoded, valid_bytes, truncated) = parse_wal_stream(&stream);
        prop_assert!(!truncated);
        prop_assert_eq!(valid_bytes, stream.len());
        prop_assert_eq!(decoded, typed_batches.clone());

        // 2. Arbitrary torn-tail truncation (SIGKILL mid-write) recovers every prior complete frame.
        let cut_len = (stream.len() * usize::from(cut_ratio)) / 1000;
        let expected_complete = boundaries.iter().filter(|&&b| b <= cut_len).count();
        let (rec_batches, rec_valid, rec_trunc) = parse_wal_stream(&stream[..cut_len]);
        prop_assert_eq!(rec_batches.len(), expected_complete);
        prop_assert_eq!(rec_batches, &typed_batches[..expected_complete]);
        let expected_valid = if expected_complete == 0 {
            0
        } else {
            boundaries[expected_complete - 1]
        };
        prop_assert_eq!(rec_valid, expected_valid);
        prop_assert_eq!(rec_trunc, cut_len > expected_valid);

        // 3. Flipping ANY single bit in the first frame MUST be rejected (CRC/magic/length check).
        let mut corrupted = encoded_frames[0].clone();
        let idx = flip_pos_seed % corrupted.len();
        corrupted[idx] ^= 1u8 << flip_bit;
        let (bad_batches, bad_valid, bad_trunc) = parse_wal_stream(&corrupted);
        prop_assert!(bad_batches.is_empty());
        prop_assert_eq!(bad_valid, 0);
        prop_assert!(bad_trunc);
    }

    #[test]
    fn fuzz_hot_wal_roundtrip_torn_tail_and_bitflip_detection(
        frames_spec in prop::collection::vec(prop::collection::vec(arb_hot_wal_op(), 1..=6), 1..=5),
        cut_ratio in 0u16..=1000,
        flip_pos_seed in any::<usize>(),
        flip_bit in 0u8..8,
    ) {
        let mut stream = Vec::new();
        let mut boundaries = Vec::with_capacity(frames_spec.len());
        let mut frames = Vec::with_capacity(frames_spec.len());
        let mut first_frame_bytes = Vec::new();

        for (idx, ops) in frames_spec.into_iter().enumerate() {
            let frame = HotWalFrame {
                seq: (idx + 1) as u64,
                ops,
            };
            let bytes = encode_hot_wal_frame(&frame).unwrap();
            if idx == 0 {
                first_frame_bytes = bytes.clone();
            }
            stream.extend_from_slice(&bytes);
            boundaries.push(stream.len());
            frames.push(frame);
        }

        // 1. Clean stream roundtrips faithfully across all 14 HotCharacterFields bitmasks.
        let (decoded, valid_bytes, truncated) = parse_hot_wal_stream(&stream);
        prop_assert!(!truncated);
        prop_assert_eq!(valid_bytes, stream.len());
        prop_assert_eq!(decoded, frames.clone());

        // 2. Arbitrary truncation recovers exact prefix of complete frames.
        let cut_len = (stream.len() * usize::from(cut_ratio)) / 1000;
        let expected_complete = boundaries.iter().filter(|&&b| b <= cut_len).count();
        let (rec_frames, rec_valid, rec_trunc) = parse_hot_wal_stream(&stream[..cut_len]);
        prop_assert_eq!(rec_frames.len(), expected_complete);
        prop_assert_eq!(rec_frames, &frames[..expected_complete]);
        let expected_valid = if expected_complete == 0 {
            0
        } else {
            boundaries[expected_complete - 1]
        };
        prop_assert_eq!(rec_valid, expected_valid);
        prop_assert_eq!(rec_trunc, cut_len > expected_valid);

        // 3. Single-bit flip anywhere in the first frame is always detected and rejected.
        let mut corrupted = first_frame_bytes;
        let idx = flip_pos_seed % corrupted.len();
        corrupted[idx] ^= 1u8 << flip_bit;
        let (bad_frames, bad_valid, bad_trunc) = parse_hot_wal_stream(&corrupted);
        prop_assert!(bad_frames.is_empty());
        prop_assert_eq!(bad_valid, 0);
        prop_assert!(bad_trunc);
    }

    #[test]
    fn fuzz_bot_chunk_roundtrip_and_adena_conservation(
        initial_adena in prop::collection::vec(arb_adena_balance(), 2..=8),
        transfers in prop::collection::vec((0u32..8, 0u32..8, 0u64..150_000), 1..=40),
    ) {
        let mut bots: Vec<BotPersistRecord> = initial_adena
            .iter()
            .enumerate()
            .map(|(i, &a)| BotPersistRecord::new(i as u32, 0, 20, a))
            .collect();
        let expected_total: u128 = bots.iter().map(|b| u128::from(b.adena)).sum();

        for (from_bot_id, to_bot_id, amount) in transfers {
            let _ = apply_wal_op(
                &mut bots,
                &WalOp::TransferAdena {
                    from_bot_id,
                    to_bot_id,
                    amount,
                },
            );
            let current_total: u128 = bots.iter().map(|b| u128::from(b.adena)).sum();
            prop_assert_eq!(current_total, expected_total, "adena must be strictly conserved");
            for b in &bots {
                prop_assert!(b.adena <= l2_economy_verified::MAX_ADENA);
                prop_assert!(b.inventory.len() <= MAX_INVENTORY_SLOTS);
            }
        }

        // BotChunk binary roundtrip.
        let chunk = BotChunk { chunk_id: 0, bots };
        let mut buf = Vec::new();
        encode_bot_chunk(&chunk, &mut buf).unwrap();
        let decoded = decode_bot_chunk(&buf, 256).unwrap();
        prop_assert_eq!(decoded, chunk);
    }

    #[test]
    fn fuzz_world_token_roundtrip_bitflip_and_corruption_handling(
        token in arb_utf8_token(),
        corrupt in prop::collection::vec(any::<u8>(), 0..=300),
        flip_seed in any::<usize>(),
        flip_bit in 0u8..8,
    ) {
        let encoded = encode_world_token_bytes(&token).unwrap();
        let parsed = parse_world_token_bytes(&encoded);
        prop_assert_eq!(parsed.as_deref(), Some(token.as_str()));

        // Flipping any single bit anywhere in the encoded world token must be rejected.
        let mut flipped = encoded;
        let idx = flip_seed % flipped.len();
        flipped[idx] ^= 1u8 << flip_bit;
        prop_assert_eq!(parse_world_token_bytes(&flipped), None);

        // Arbitrary raw and magic-prefixed corrupt bytes must never panic.
        let _ = parse_world_token_bytes(&corrupt);
        let mut prefixed = Vec::with_capacity(corrupt.len() + 4);
        prefixed.extend_from_slice(&WORLD_TOKEN_MAGIC);
        prefixed.extend_from_slice(&corrupt);
        let _ = parse_world_token_bytes(&prefixed);
    }

    #[test]
    fn fuzz_streaming_snapshot_v2_multichunk_cow_and_partial_delta(
        extra_bots in 1usize..=270,
        chunk0_adena in arb_adena_balance(),
        chunk1_adena in arb_adena_balance(),
        xfer_amount in 0u64..100_000,
        delta_delta_adena in 0u64..50_000,
        snapshot_seq in 1u64..10_000,
        flip_seed in any::<usize>(),
        flip_bit in 0u8..8,
        trunc_ratio in 0u16..1000,
    ) {
        // Build >= 2 chunks (257..=526 bots; CHUNK_SIZE == 256) so cross-chunk transfers,
        // multi-chunk full snapshots, and strict-subset partial deltas are all exercised.
        let total_bots = CHUNK_SIZE + extra_bots;
        let bot_c0 = 0u32;
        let bot_c1 = CHUNK_SIZE as u32;
        let mut bots = Vec::with_capacity(total_bots);
        for i in 0..total_bots {
            let adena = if i == bot_c0 as usize {
                chunk0_adena
            } else if i == bot_c1 as usize {
                chunk1_adena
            } else {
                (i as u64) * 10
            };
            bots.push(BotPersistRecord::new(i as u32, (i % 10) as u16, 20, adena));
        }

        let mut cow = ChunkedCowState::from_bots(bots);
        prop_assert!(cow.chunks.len() >= 2);
        let total_adena = cow.total_adena();

        // Cross-chunk TransferAdena (chunk 0 -> chunk 1 and back) must strictly conserve adena.
        let _ = cow.apply_op(&WalOp::TransferAdena {
            from_bot_id: bot_c0,
            to_bot_id: bot_c1,
            amount: xfer_amount,
        });
        prop_assert_eq!(cow.total_adena(), total_adena);
        let _ = cow.apply_op(&WalOp::TransferAdena {
            from_bot_id: bot_c1,
            to_bot_id: bot_c0,
            amount: xfer_amount / 2,
        });
        prop_assert_eq!(cow.total_adena(), total_adena);

        // Multi-chunk Full V2 snapshot roundtrip.
        let full_chunks: Vec<Arc<BotChunk>> = cow.capture_full_cow();
        prop_assert!(full_chunks.len() >= 2);
        let full_bytes = encode_streaming_snapshot_v2_bytes(
            snapshot_seq,
            u64::MAX,
            cow.bot_count as u32,
            false,
            &full_chunks,
        )
        .unwrap();
        let decoded_full = decode_streaming_snapshot_v2(&full_bytes).unwrap();
        prop_assert!(!decoded_full.is_delta);
        prop_assert_eq!(decoded_full.snapshot_seq, snapshot_seq);
        prop_assert_eq!(decoded_full.total_bots, cow.bot_count as u32);
        prop_assert_eq!(decoded_full.chunks.len(), full_chunks.len());
        for (dec, orig) in decoded_full.chunks.iter().zip(full_chunks.iter()) {
            prop_assert_eq!(dec, orig.as_ref());
        }

        // Single-bit flip & prefix truncation on multi-chunk full V2 snapshot must fail.
        let mut flipped = full_bytes.clone();
        let idx = flip_seed % flipped.len();
        flipped[idx] ^= 1u8 << flip_bit;
        prop_assert!(decode_streaming_snapshot_v2(&flipped).is_err());

        let cut_len = (full_bytes.len() * usize::from(trunc_ratio)) / 1000;
        if cut_len < full_bytes.len() {
            prop_assert!(decode_streaming_snapshot_v2(&full_bytes[..cut_len]).is_err());
        }

        // Clear dirty bitmap and mutate ONLY chunk 1 (bot_c1) -> strict partial delta (1 < n_chunks, chunk_id == 1).
        cow.clear_dirty_after_full();
        prop_assert_eq!(cow.dirty_chunk_count(), 0);
        let mutated = cow.apply_op(&WalOp::SetItem {
            bot_id: bot_c1,
            item_id: ADENA_ITEM_ID,
            count: delta_delta_adena,
        });
        prop_assert!(mutated);
        prop_assert_eq!(cow.dirty_chunk_count(), 1);

        let dirty_chunks = cow.capture_dirty_cow();
        prop_assert_eq!(dirty_chunks.len(), 1);
        prop_assert_eq!(dirty_chunks[0].chunk_id, 1);

        let delta_bytes = encode_streaming_snapshot_v2_bytes(
            snapshot_seq + 1,
            snapshot_seq,
            cow.bot_count as u32,
            true,
            &dirty_chunks,
        )
        .unwrap();
        let decoded_delta = decode_streaming_snapshot_v2(&delta_bytes).unwrap();
        prop_assert!(decoded_delta.is_delta);
        prop_assert_eq!(decoded_delta.snapshot_seq, snapshot_seq + 1);
        prop_assert_eq!(decoded_delta.base_seq, snapshot_seq);
        prop_assert_eq!(decoded_delta.chunks.len(), 1);
        prop_assert_eq!(decoded_delta.chunks[0].chunk_id, 1);
        prop_assert_eq!(&decoded_delta.chunks[0], dirty_chunks[0].as_ref());

        // Single-bit flip on partial delta snapshot must also fail.
        let mut flipped_delta = delta_bytes;
        let d_idx = flip_seed % flipped_delta.len();
        flipped_delta[d_idx] ^= 1u8 << flip_bit;
        prop_assert!(decode_streaming_snapshot_v2(&flipped_delta).is_err());
    }
}

#[test]
fn world_token_length_boundaries_exact() {
    assert!(encode_world_token_bytes("").is_err());

    let max_ok = "a".repeat(MAX_WORLD_TOKEN_BYTES);
    let encoded_max = encode_world_token_bytes(&max_ok).unwrap();
    assert_eq!(parse_world_token_bytes(&encoded_max).as_deref(), Some(max_ok.as_str()));

    let too_long = "a".repeat(MAX_WORLD_TOKEN_BYTES + 1);
    assert!(encode_world_token_bytes(&too_long).is_err());
}
