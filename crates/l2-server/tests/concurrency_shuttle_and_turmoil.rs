#![forbid(unsafe_code)]
//! Pillar 4 fixed-seed concurrency (`shuttle`) and simulated-network (`turmoil`) harnesses.
//!
//! Scope:
//! 1. `shuttle` exercises coarse-grained lock-acquisition linearizability across all `3! = 6`
//!    permutations of concurrent `WorldStore::settle_player_trade` (multi-item offer: stackable
//!    Adena + non-stackable weapon) and `WorldStore::debit_character_adena_atomic` calls under a
//!    fixed-seed PCT scheduler (`PctScheduler::new_from_seed`), checking the persistence-layer
//!    safety properties corresponding to `formal/tla/PlayerTradeCommit.tla` (`NoDoubleCommit`,
//!    `NoNegativeBalance`, `Conservation`, and atomic multi-item `ItemChanged` rollback).
//!    Session-level `WorldState` invariants remain model-checked in `PlayerTradeCommit.tla`.
//! 2. `turmoil` exercises the `l2-c4-protocol` (`TcpStreamFramer` + `C4XorCipher` + `GameRequest` /
//!    `encode_trade_start` / `encode_trade_done`) + `WorldStore::settle_player_trade` pipeline over
//!    fixed-seed `turmoil::net` virtual TCP links (`SmallRng::seed_from_u64`), mirroring
//!    `l2-net-tokio`'s biased shutdown/cancel select (no fabricated socket read timeout) across
//!    healthy, `turmoil::hold` / `release` delayed-segment, and mid-frame `turmoil::partition` runs.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use l2_c4_protocol::crypto::C4XorCipher;
use l2_c4_protocol::economy_responses::{encode_trade_start, TRADE_ITEM_F64_STRIDE};
use l2_c4_protocol::framing::{frame_packet, unframe_body, TcpStreamFramer};
use l2_c4_protocol::game_requests::{decode_game_request, GameRequest};
use l2_c4_protocol::game_responses::encode_trade_done;
use l2_c4_protocol::wire::{PacketReader, PacketWriter};
use l2_server::persistence::{
    NewCharacterSpec, NewItemSpec, PlayerTradeFailure, PlayerTradeLineSpec, WorldStore,
};
use rand::{rngs::SmallRng, SeedableRng};

const ADENA_ITEM_ID: u32 = 57;
const DRACONIC_BOW_ITEM_ID: u32 = 7575;
const SHUTTLE_PCT_SEED: u64 = 0x4c32_534f_4c4f_c401;
const TURMOIL_RNG_SEED: u64 = 0x4c32_534f_4c4f_c402;

struct BootstrappedTraders {
    store: WorldStore,
    char_a: i64,
    char_b: i64,
    adena_obj_a: i64,
    bow_obj_a: i64,
    adena_obj_b: i64,
}

fn bootstrap_two_traders(db_path: &Path, init_a: i64, init_b: i64) -> BootstrappedTraders {
    let (mut store, _) = WorldStore::open(db_path).expect("open isolated WorldStore");
    store
        .ensure_account("headless_1", "pw")
        .expect("create headless_1");
    store
        .ensure_account("headless_2", "pw")
        .expect("create headless_2");

    let make_spec = |username: &str, name: &str, items: Vec<NewItemSpec>| NewCharacterSpec {
        username: username.to_string(),
        name: name.to_string(),
        class_id: 0,
        race: 0,
        sex: 0,
        face: 0,
        hair: 0,
        hair_color: 0,
        level: 20,
        hp: 500.0,
        max_hp: 500.0,
        mp: 200.0,
        max_mp: 200.0,
        cp: 300.0,
        max_cp: 300.0,
        loc_x: 83_400,
        loc_y: 147_900,
        loc_z: -3_400,
        starter_items: items,
        starter_skills: Vec::new(),
        starter_shortcuts: Vec::new(),
    };

    let char_a = store
        .create_character(make_spec(
            "headless_1",
            "HeadlessChar1",
            vec![
                NewItemSpec {
                    self_id: ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: init_a,
                    equipped: false,
                    slot: 0,
                    class1: 4,
                    class2: 3,
                },
                NewItemSpec {
                    self_id: DRACONIC_BOW_ITEM_ID,
                    name: "Draconic Bow".to_string(),
                    amount: 1,
                    equipped: false,
                    slot: 0,
                    class1: 0,
                    class2: 0,
                },
            ],
        ))
        .expect("create HeadlessChar1");
    let char_b = store
        .create_character(make_spec(
            "headless_2",
            "HeadlessChar2",
            vec![NewItemSpec {
                self_id: ADENA_ITEM_ID,
                name: "Adena".to_string(),
                amount: init_b,
                equipped: false,
                slot: 0,
                class1: 4,
                class2: 3,
            }],
        ))
        .expect("create HeadlessChar2");

    let adena_obj_a = char_a
        .items
        .iter()
        .find(|it| it.self_id == ADENA_ITEM_ID)
        .expect("char_a adena")
        .id;
    let bow_obj_a = char_a
        .items
        .iter()
        .find(|it| it.self_id == DRACONIC_BOW_ITEM_ID)
        .expect("char_a bow")
        .id;
    let adena_obj_b = char_b
        .items
        .iter()
        .find(|it| it.self_id == ADENA_ITEM_ID)
        .expect("char_b adena")
        .id;

    BootstrappedTraders {
        store,
        char_a: char_a.id,
        char_b: char_b.id,
        adena_obj_a,
        bow_obj_a,
        adena_obj_b,
    }
}

fn current_adena(store: &WorldStore, char_id: i64) -> i64 {
    let ch = store.character_by_id(char_id).expect("character exists");
    ch.items
        .iter()
        .filter(|it| it.self_id == ADENA_ITEM_ID)
        .map(|it| it.amount)
        .sum()
}

fn item_rows_and_amount(store: &WorldStore, char_id: i64, self_id: u32) -> (usize, i64) {
    let ch = store.character_by_id(char_id).expect("character exists");
    ch.items
        .iter()
        .filter(|it| it.self_id == self_id)
        .fold((0usize, 0i64), |(rows, amt), it| (rows + 1, amt + it.amount))
}

#[test]
fn shuttle_world_store_trade_settlement_linearizability_and_rollback() {
    const INIT_A: i64 = 1_000;
    const INIT_B: i64 = 600;
    const OFFER_A: i64 = 800;
    const OFFER_B: i64 = 300;
    // Chosen specifically so that:
    // - If ExternalDebit(600) runs BEFORE trade: debit SUCCEEDS (A: 400 < 800) and BOTH trades roll back (`ItemChanged`).
    // - If either trade runs BEFORE ExternalDebit(600): trade COMMITS (A: 1000 - 800 + 300 = 500 < 600),
    //   the duplicate trade rolls back (`ItemChanged`), AND ExternalDebit(600) FAILS (`500 < 600`).
    const COMPETING_DEBIT_A: i64 = 600;
    const INITIAL_TOTAL: i64 = INIT_A + INIT_B;

    let seen_permutations = Arc::new(std::sync::Mutex::new(BTreeSet::<[u8; 3]>::new()));
    let saw_settle1_win = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saw_settle2_win = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saw_debit_rollback = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saw_debit_rejected_post_trade = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let perms_c = Arc::clone(&seen_permutations);
    let win1_c = Arc::clone(&saw_settle1_win);
    let win2_c = Arc::clone(&saw_settle2_win);
    let rollback_c = Arc::clone(&saw_debit_rollback);
    let debit_rej_c = Arc::clone(&saw_debit_rejected_post_trade);

    let scheduler = shuttle::scheduler::PctScheduler::new_from_seed(SHUTTLE_PCT_SEED, 3, 64);
    let runner = shuttle::Runner::new(scheduler, Default::default());
    runner.run(move || {
        let BootstrappedTraders {
            store,
            char_a,
            char_b,
            adena_obj_a,
            bow_obj_a,
            adena_obj_b,
        } = bootstrap_two_traders(Path::new(":memory:"), INIT_A, INIT_B);
        let shared = shuttle::sync::Arc::new(shuttle::sync::Mutex::new((
            store,
            Vec::<u8>::with_capacity(3),
        )));

        let offer_a = vec![
            PlayerTradeLineSpec {
                object_id: adena_obj_a,
                self_id: ADENA_ITEM_ID,
                amount: OFFER_A,
                expected_enchant: 0,
                stackable: true,
            },
            PlayerTradeLineSpec {
                object_id: bow_obj_a,
                self_id: DRACONIC_BOW_ITEM_ID,
                amount: 1,
                expected_enchant: 0,
                stackable: false,
            },
        ];
        let offer_b = vec![PlayerTradeLineSpec {
            object_id: adena_obj_b,
            self_id: ADENA_ITEM_ID,
            amount: OFFER_B,
            expected_enchant: 0,
            stackable: true,
        }];

        // Task 1: Primary TradeDone settlement
        let s1 = shuttle::sync::Arc::clone(&shared);
        let oa1 = offer_a.clone();
        let ob1 = offer_b.clone();
        let t_settle1 = shuttle::thread::spawn(move || {
            let mut guard = s1.lock().expect("store lock");
            guard.1.push(1);
            guard
                .0
                .settle_player_trade(char_a, char_b, &oa1, &ob1, 100_000.0, 100_000.0)
        });

        // Task 2: Competing atomic Adena debit (`600` Adena from A)
        let s2 = shuttle::sync::Arc::clone(&shared);
        let t_ext_debit = shuttle::thread::spawn(move || {
            let mut guard = s2.lock().expect("store lock");
            guard.1.push(2);
            guard.0.debit_character_adena_atomic(char_a, COMPETING_DEBIT_A)
        });

        // Task 3: Competing duplicate settlement replay with the exact same locked multi-item offers
        let s3 = shuttle::sync::Arc::clone(&shared);
        let t_settle2 = shuttle::thread::spawn(move || {
            let mut guard = s3.lock().expect("store lock");
            guard.1.push(3);
            guard
                .0
                .settle_player_trade(char_a, char_b, &offer_a, &offer_b, 100_000.0, 100_000.0)
        });

        let r_settle1 = t_settle1.join().expect("join settle1");
        let r_debit = t_ext_debit.join().expect("join debit");
        let r_settle2 = t_settle2.join().expect("join settle2");

        let trade_commits = usize::from(r_settle1.is_ok()) + usize::from(r_settle2.is_ok());
        let debit_succeeded = r_debit.is_ok();
        let external_sink = if debit_succeeded { COMPETING_DEBIT_A } else { 0 };

        let guard = shared.lock().expect("final lock");
        let order: [u8; 3] = guard.1.as_slice().try_into().expect("3 tasks executed");
        perms_c.lock().expect("perms lock").insert(order);

        let bal_a = current_adena(&guard.0, char_a);
        let bal_b = current_adena(&guard.0, char_b);
        let bow_a = item_rows_and_amount(&guard.0, char_a, DRACONIC_BOW_ITEM_ID);
        let bow_b = item_rows_and_amount(&guard.0, char_b, DRACONIC_BOW_ITEM_ID);

        // Invariant 1 (`NoDoubleCommit` + exact unique non-stackable weapon row/amount conservation)
        assert!(
            trade_commits <= 1,
            "duplicate trade settlement committed twice: r1={r_settle1:?}, r2={r_settle2:?}"
        );
        assert_eq!(
            (bow_a.0 + bow_b.0, bow_a.1 + bow_b.1),
            (1, 1),
            "unique Draconic Bow must exist as exactly 1 row of amount 1 across traders (a={bow_a:?}, b={bow_b:?})"
        );

        // Invariant 2 (`NoNegativeBalance` & `Conservation`)
        assert!(bal_a >= 0 && bal_b >= 0, "negative balance: A={bal_a}, B={bal_b}");
        assert_eq!(
            bal_a + bal_b + external_sink,
            INITIAL_TOTAL,
            "adena conservation violated: A={bal_a}, B={bal_b}, sink={external_sink}"
        );

        // Invariant 3: Exact post-states for commit-first vs debit-first linearizations
        if trade_commits == 1 {
            if r_settle1.is_ok() {
                win1_c.store(true, std::sync::atomic::Ordering::Relaxed);
                assert_eq!(r_settle2, Err(PlayerTradeFailure::ItemChanged));
            } else {
                win2_c.store(true, std::sync::atomic::Ordering::Relaxed);
                assert_eq!(r_settle1, Err(PlayerTradeFailure::ItemChanged));
            }
            // Post-trade A has 500 < 600, so competing debit of 600 MUST have been rejected.
            assert!(
                !debit_succeeded,
                "post-trade balance 500 must reject 600-adena debit (order={order:?})"
            );
            debit_rej_c.store(true, std::sync::atomic::Ordering::Relaxed);
            assert_eq!((bal_a, bal_b), (INIT_A - OFFER_A + OFFER_B, INIT_B - OFFER_B + OFFER_A));
            assert_eq!(
                (bow_a, bow_b),
                ((0, 0), (1, 1)),
                "committed trade must transfer the single Draconic Bow row to B"
            );
        } else {
            assert_eq!(order[0], 2, "only debit-first order can block both settlements");
            assert!(debit_succeeded, "if neither trade committed, competing debit must have won");
            assert_eq!(r_settle1, Err(PlayerTradeFailure::ItemChanged));
            assert_eq!(r_settle2, Err(PlayerTradeFailure::ItemChanged));
            assert_eq!((bal_a, bal_b), (INIT_A - COMPETING_DEBIT_A, INIT_B));
            assert_eq!(
                (bow_a, bow_b),
                ((1, 1), (0, 0)),
                "rolled-back multi-item trade must leave the single Draconic Bow row with A"
            );
            rollback_c.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });

    let perms = seen_permutations.lock().expect("final perms lock");
    assert_eq!(
        perms.len(),
        6,
        "fixed-seed PCT must cover all 3! = 6 lock acquisition permutations, got: {perms:?}"
    );
    assert!(saw_settle1_win.load(std::sync::atomic::Ordering::Relaxed));
    assert!(saw_settle2_win.load(std::sync::atomic::Ordering::Relaxed));
    assert!(saw_debit_rejected_post_trade.load(std::sync::atomic::Ordering::Relaxed));
    assert!(saw_debit_rollback.load(std::sync::atomic::Ordering::Relaxed));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FaultMode {
    Healthy,
    HoldAndReleaseMidFrame,
    PartitionAndCancelMidFrame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ServerExit {
    NotExited,
    SettledAndAcked,
    CancelledMidFrame,
    PeerEofBeforeCommit,
    IoError,
}

async fn read_one_decrypted_frame(
    stream: &mut turmoil::net::TcpStream,
    framer: &mut TcpStreamFramer,
    frames: &mut Vec<Vec<u8>>,
    rx_cipher: &mut C4XorCipher,
) -> std::io::Result<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut buf = [0u8; 64];
    while frames.is_empty() {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "unexpected EOF waiting for C4 frame",
            ));
        }
        framer
            .push_chunk(&buf[..n], frames)
            .map_err(|bad| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("bad frame {bad}")))?;
    }
    let raw = frames.remove(0);
    let mut body = unframe_body(&raw)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("unframe failed: {e:?}")))?
        .to_vec();
    rx_cipher.decrypt_in_place(&mut body);
    Ok(body)
}

/// Runs a fixed-seed `turmoil` C4 encrypted TCP trade pipeline (`TcpStreamFramer` + `C4XorCipher`
/// + `GameRequest` / `encode_trade_start` / `encode_trade_done` + two-sided `WorldStore::settle_player_trade`),
/// mirroring `l2-net-tokio`'s biased cancel/shutdown select (no fabricated socket read timeout).
fn run_turmoil_c4_trade_scenario(mode: FaultMode) -> turmoil::Result<(i64, i64, usize, ServerExit)> {
    const XOR_KEY: [u8; 8] = [0x94, 0x35, 0x00, 0x00, 0xa1, 0x6c, 0x54, 0x87];
    const INIT_A: i64 = 1_000;
    const INIT_B: i64 = 600;
    const OFFER_A: i32 = 800;
    const OFFER_B: i64 = 300;

    let BootstrappedTraders {
        store,
        char_a,
        char_b,
        adena_obj_a,
        bow_obj_a: _,
        adena_obj_b,
    } = bootstrap_two_traders(Path::new(":memory:"), INIT_A, INIT_B);
    let char_b_i32 = i32::try_from(char_b).expect("char_b fits i32");
    let adena_obj_a_i32 = i32::try_from(adena_obj_a).expect("adena_obj_a fits i32");

    let shared_store = Arc::new(std::sync::Mutex::new(store));
    let pending_on_exit = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let exit_reason = Arc::new(std::sync::Mutex::new(ServerExit::NotExited));
    let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);

    let store_srv = Arc::clone(&shared_store);
    let pending_srv = Arc::clone(&pending_on_exit);
    let exit_srv = Arc::clone(&exit_reason);
    let store_cli = Arc::clone(&shared_store);
    let exit_cli = Arc::clone(&exit_reason);

    let rng = SmallRng::seed_from_u64(TURMOIL_RNG_SEED);
    let mut sim = turmoil::Builder::new()
        .simulation_duration(Duration::from_secs(10))
        .min_message_latency(Duration::from_millis(1))
        .max_message_latency(Duration::from_millis(10))
        .build_with_rng(Box::new(rng));

    sim.host("gameserver", move || {
        let store = Arc::clone(&store_srv);
        let pending_out = Arc::clone(&pending_srv);
        let exit_out = Arc::clone(&exit_srv);
        let mut cancel_rx = cancel_rx.clone();
        async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = turmoil::net::TcpListener::bind("0.0.0.0:7777").await?;
            let (mut sock, _) = listener.accept().await?;

            let mut rx_cipher = C4XorCipher::new(XOR_KEY);
            let mut tx_cipher = C4XorCipher::new(XOR_KEY);
            rx_cipher.enable();
            tx_cipher.enable();
            let mut framer = TcpStreamFramer::new();
            let mut frames = Vec::new();

            // Phase 1: receive encrypted `TradeRequest` (0x15) + `AddTradeItem` (0x16)
            let body0 = read_one_decrypted_frame(&mut sock, &mut framer, &mut frames, &mut rx_cipher).await?;
            assert_eq!(
                decode_game_request(&body0).expect("decode TradeRequest"),
                GameRequest::TradeRequest {
                    target_id: char_b_i32
                }
            );

            let body1 = read_one_decrypted_frame(&mut sock, &mut framer, &mut frames, &mut rx_cipher).await?;
            let staged_offer_a = match decode_game_request(&body1).expect("decode AddTradeItem") {
                GameRequest::AddTradeItem {
                    trade_id: 1,
                    object_id,
                    count,
                } => PlayerTradeLineSpec {
                    object_id: i64::from(object_id),
                    self_id: ADENA_ITEM_ID,
                    amount: i64::from(count),
                    expected_enchant: 0,
                    stackable: true,
                },
                other => panic!("unexpected packet: {other:?}"),
            };
            let locked_offer_b = PlayerTradeLineSpec {
                object_id: adena_obj_b,
                self_id: ADENA_ITEM_ID,
                amount: OFFER_B,
                expected_enchant: 0,
                stackable: true,
            };

            // Reply with encrypted `TradeStart` (0x1e)
            let row: [f64; TRADE_ITEM_F64_STRIDE] = [
                4.0,
                f64::from(adena_obj_a_i32),
                f64::from(ADENA_ITEM_ID),
                f64::from(OFFER_A),
                3.0,
                0.0,
                0.0,
            ];
            let mut reply_body = encode_trade_start(char_b_i32, &row);
            tx_cipher.encrypt_in_place(&mut reply_body);
            let reply_framed = frame_packet(&reply_body).expect("frame TradeStart");
            sock.write_all(&reply_framed).await?;

            // Phase 2: mirror `l2-net-tokio`'s biased cancel/shutdown select (blocking on `sock.read`
            // until complete frame, EOF, I/O error, or explicit cancel signal — zero fabricated timeout).
            let mut buf = [0u8; 64];
            let reason = loop {
                if *cancel_rx.borrow() {
                    break ServerExit::CancelledMidFrame;
                }
                let read_res = tokio::select! {
                    biased;
                    _ = cancel_rx.changed() => break ServerExit::CancelledMidFrame,
                    res = sock.read(&mut buf) => res,
                };
                match read_res {
                    Ok(0) => break ServerExit::PeerEofBeforeCommit,
                    Err(_) => break ServerExit::IoError,
                    Ok(n) => {
                        framer
                            .push_chunk(&buf[..n], &mut frames)
                            .expect("TradeDone chunk");
                        if !frames.is_empty() {
                            let raw_done = frames.remove(0);
                            let mut done_body = unframe_body(&raw_done).expect("done body").to_vec();
                            rx_cipher.decrypt_in_place(&mut done_body);
                            let approved = decode_game_request(&done_body).expect("decode TradeDone")
                                == (GameRequest::TradeDone { response: 1 });
                            let settled = if approved {
                                let mut guard = store.lock().expect("store lock");
                                guard
                                    .settle_player_trade(
                                        char_a,
                                        char_b,
                                        std::slice::from_ref(&staged_offer_a),
                                        std::slice::from_ref(&locked_offer_b),
                                        100_000.0,
                                        100_000.0,
                                    )
                                    .expect("settle valid unpartitioned trade");
                                true
                            } else {
                                false
                            };
                            let mut done_reply = encode_trade_done(settled);
                            tx_cipher.encrypt_in_place(&mut done_reply);
                            let ack_framed = frame_packet(&done_reply).expect("frame TradeDone reply");
                            sock.write_all(&ack_framed).await?;
                            break ServerExit::SettledAndAcked;
                        }
                    }
                }
            };
            pending_out.store(framer.pending_bytes(), std::sync::atomic::Ordering::Relaxed);
            *exit_out.lock().expect("exit lock") = reason;
            Ok(())
        }
    });

    sim.client("headless_1", async move {
        use tokio::io::AsyncWriteExt;
        let mut stream = turmoil::net::TcpStream::connect("gameserver:7777").await?;
        let mut tx_cipher = C4XorCipher::new(XOR_KEY);
        let mut rx_cipher = C4XorCipher::new(XOR_KEY);
        tx_cipher.enable();
        rx_cipher.enable();
        let mut client_framer = TcpStreamFramer::new();
        let mut client_frames = Vec::new();

        // Send `TradeRequest` (0x15) + `AddTradeItem` (0x16) across fragmented TCP writes
        let mut p1 = PacketWriter::with_capacity(0x15, 8);
        p1.write_d(char_b_i32);
        let mut b1 = p1.finish(false);
        tx_cipher.encrypt_in_place(&mut b1[..5]);
        let f1 = frame_packet(&b1[..5]).expect("frame TradeRequest");

        let mut p2 = PacketWriter::with_capacity(0x16, 16);
        p2.write_d(1).write_d(adena_obj_a_i32).write_d(OFFER_A);
        let mut b2 = p2.finish(false);
        tx_cipher.encrypt_in_place(&mut b2[..13]);
        let f2 = frame_packet(&b2[..13]).expect("frame AddTradeItem");

        stream.write_all(&f1[..3]).await?;
        stream.write_all(&f1[3..]).await?;
        stream.write_all(&f2).await?;

        // Frame, decrypt, and verify `TradeStart` (0x1e) completely so zero residual bytes remain
        let trade_start_plain = read_one_decrypted_frame(
            &mut stream,
            &mut client_framer,
            &mut client_frames,
            &mut rx_cipher,
        )
        .await?;
        assert_eq!(trade_start_plain[0], 0x1e);
        let mut ts_reader = PacketReader::new(&trade_start_plain);
        assert_eq!(ts_reader.read_d().expect("partner_id"), char_b_i32);
        assert_eq!(ts_reader.read_h().expect("item_count"), 1);

        // Build `TradeDone(1)` (0x17: 5-byte body -> 7-byte frame)
        let mut p3 = PacketWriter::with_capacity(0x17, 8);
        p3.write_d(1);
        let mut b3 = p3.finish(false);
        tx_cipher.encrypt_in_place(&mut b3[..5]);
        let f3 = frame_packet(&b3[..5]).expect("frame TradeDone");
        assert_eq!(f3.len(), 7);

        match mode {
            FaultMode::Healthy => {
                stream.write_all(&f3[..3]).await?;
                stream.write_all(&f3[3..]).await?;
                let done_plain = read_one_decrypted_frame(
                    &mut stream,
                    &mut client_framer,
                    &mut client_frames,
                    &mut rx_cipher,
                )
                .await?;
                assert_eq!(done_plain, encode_trade_done(true));
                assert_eq!(client_framer.pending_bytes(), 0);
            }
            FaultMode::HoldAndReleaseMidFrame => {
                stream.write_all(&f3[..3]).await?;
                // 50ms > 10ms max_message_latency guarantees first 3 bytes are delivered before hold.
                tokio::time::sleep(Duration::from_millis(50)).await;
                turmoil::hold("headless_1", "gameserver");
                stream.write_all(&f3[3..]).await?;
                tokio::time::sleep(Duration::from_millis(200)).await;
                // Mid-hold witness: while trailing 4 bytes are held in transit, trade MUST still be unsettled.
                assert_eq!(*exit_cli.lock().expect("mid-hold exit lock"), ServerExit::NotExited);
                {
                    let guard = store_cli.lock().expect("mid-hold store lock");
                    assert_eq!(
                        (current_adena(&guard, char_a), current_adena(&guard, char_b)),
                        (INIT_A, INIT_B),
                        "trade must remain uncommitted while trailing bytes are held by turmoil::hold"
                    );
                }
                turmoil::release("headless_1", "gameserver");
                let done_plain = read_one_decrypted_frame(
                    &mut stream,
                    &mut client_framer,
                    &mut client_frames,
                    &mut rx_cipher,
                )
                .await?;
                assert_eq!(done_plain, encode_trade_done(true));
                assert_eq!(client_framer.pending_bytes(), 0);
            }
            FaultMode::PartitionAndCancelMidFrame => {
                stream.write_all(&f3[..3]).await?;
                // 50ms > 10ms max_message_latency ensures first 3 bytes arrive in server's framer.
                tokio::time::sleep(Duration::from_millis(50)).await;
                turmoil::partition("headless_1", "gameserver");
                // Any subsequent bytes sent over the partitioned link never arrive at gameserver.
                stream.write_all(&f3[3..]).await?;
                tokio::time::sleep(Duration::from_millis(200)).await;
                // Trigger session read-cancel (`l2-net-tokio` `read_cancel_tx` / `shutdown_tx` analog).
                cancel_tx.send(true).expect("signal session cancel");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
        Ok(())
    });

    sim.run()?;

    let guard = shared_store.lock().expect("final store lock");
    let bal_a = current_adena(&guard, char_a);
    let bal_b = current_adena(&guard, char_b);
    let pending = pending_on_exit.load(std::sync::atomic::Ordering::Relaxed);
    let reason = *exit_reason.lock().expect("final exit lock");
    Ok((bal_a, bal_b, pending, reason))
}

#[test]
fn turmoil_c4_tcp_trade_hold_release_and_mid_frame_partition_rollback() -> turmoil::Result {
    // 1. Positive control: fragmented TCP stream settles two-sided trade (A: 1000-800+300=500, B: 600-300+800=1100)
    //    and client frames + decrypts the exact `encode_trade_done(true)` reply.
    let (ok_a, ok_b, ok_pending, ok_exit) = run_turmoil_c4_trade_scenario(FaultMode::Healthy)?;
    assert_eq!(
        (ok_a, ok_b, ok_pending, ok_exit),
        (500, 1_100, 0, ServerExit::SettledAndAcked),
        "healthy turmoil C4 TCP trade must settle two-sided balances and decrypt TradeDone(true)"
    );

    // 2. Delayed-segment positive control (`turmoil::hold` + `turmoil::release` mid-frame):
    //    proves `TcpStreamFramer` + `C4XorCipher` reassemble a held `TradeDone` split across 200ms network delay.
    let (held_a, held_b, held_pending, held_exit) =
        run_turmoil_c4_trade_scenario(FaultMode::HoldAndReleaseMidFrame)?;
    assert_eq!(
        (held_a, held_b, held_pending, held_exit),
        (500, 1_100, 0, ServerExit::SettledAndAcked),
        "held-and-released mid-frame TradeDone must reassemble and settle cleanly"
    );

    // 3. Partition negative control (`turmoil::partition` after 3 of 7 `TradeDone` bytes + session cancel):
    //    proves the truncated frame remains buffered (`pending == 3`), exits specifically via
    //    `ServerExit::CancelledMidFrame`, and leaves `WorldStore` balances untouched at `(1_000, 600)`.
    let (part_a, part_b, part_pending, part_exit) =
        run_turmoil_c4_trade_scenario(FaultMode::PartitionAndCancelMidFrame)?;
    assert_eq!(
        (part_a, part_b, part_pending, part_exit),
        (1_000, 600, 3, ServerExit::CancelledMidFrame),
        "mid-frame turmoil partition must exit via CancelledMidFrame with 3 unframed bytes and untouched balances"
    );
    Ok(())
}
