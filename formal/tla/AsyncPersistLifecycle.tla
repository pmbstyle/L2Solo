------------------------ MODULE AsyncPersistLifecycle ------------------------
(*
 * Clean-room TLA+ specification for EnterWorld -> in-memory inventory/adena
 * mutations -> async SQLite checkpoint/flush -> rapid Logout + re-EnterWorld.
 *
 * Source read at ae3cc1245:
 * - crates/l2-server/src/persistence.rs:
 *     PendingHot (551-563), apply_pending (1336-1363),
 *     after_record (3937-3943), record_location (4088-4102),
 *     record_vitals (4105-4132), record_experience (4134-4145),
 *     record_item_amount (4147-4182), write_pending_entry (4184-4214),
 *     flush_hot_wal (4227-4242), checkpoint (4244-4252),
 *     flush_pending_chars_in_tx (6744-6755).
 * - crates/l2-server/src/game_server/session.rs:
 *     despawn_session_actor (31-236, specifically lines 211-221).
 * - crates/l2-server/src/game_server/interaction.rs:
 *     on_restart (849-880), on_logout (882-895).
 * - crates/l2-server/src/game_server/enter_world.rs:
 *     on_enter_world (71-140, 200-255).
 * - crates/l2-server/src/game_server/mod.rs:
 *     periodic flush_hot_wal (1355-1374), checkpoint (1597-1606).
 *
 * Source gaps documented (model keeps the canonical safety contract):
 * - session.rs:211-221: despawn_session_actor flushes hot WAL via
 *   record_vitals(..., true) ONLY when live_state is Some(...). In the else
 *   branch (lines 218-221, entity absent from hot_world), it writes effects
 *   and cooldowns without calling flush_hot_wal(). Moreover, both branches
 *   discard errors with `let _ =`.
 * - enter_world.rs:85-102: on_enter_world loads `ch = st.character_by_id`
 *   (line 89) BEFORE calling despawn_session_actor on an existing prev_conn
 *   (line 100), so a reconnect taking over a live session reads a snapshot
 *   taken prior to prev_conn's logout save.
 * - persistence.rs:4207-4212: write_pending_entry issues UPDATE items SET
 *   amount = ?1 without deleting zero-amount rows.
 * - persistence.rs:4147-4182: record_item_amount stores an absolute amount
 *   in pending.item_amounts without a transactional delta guard (safe today
 *   because store.lock() serializes callers and rift.rs:1231 is inside
 *   #[cfg(test)] — there are currently zero non-test callers).
 *
 * Model scope and assumptions:
 * - Models one character transferring homogeneous inventory units between
 *   player inventory (inv) and an external sink/world pool (pool), plus
 *   in-memory PendingHot overlay, durable SQLite rows (dbInv, dbPool),
 *   async checkpoint/flush, rapid logout, and immediate re-EnterWorld.
 * - Explicitly out of scope:
 *     * power-loss durability under SQLite synchronous=NORMAL
 *     * Rust fixed integer widths / f64 precision vs unbounded integers
 *     * multi-character party/trade transactions (modeled separately)
 *     * skill cooldown and effect JSON serialization details
 * - Canonical safe relog contract modeled here:
 *     * Logout flushes pending hot updates to SQLite before entering "offline"
 *       (WaitDurable flush barrier).
 *     * EnterWorld reads the flushed/overlaid latest version (never a stale
 *       pre-flush snapshot) and clears any previous live session first.
 *     * Async checkpoint writes pending into db atomically and clears dirty.
 * - Weak fairness holds on FlushCheckpoint, FinishLogout, and FinishEnterWorld.
 *)
EXTENDS Integers

CONSTANTS
    InitInv,
    InitPool,
    MaxOps,
    AllowAsyncFlush

TotalUnits == InitInv + InitPool
Phases == {"in_world", "logging_out", "offline", "entering"}

VARIABLES
    phase,
    opsDone,
    memInv,
    memPool,
    memVer,
    pendingDirty,
    pendingInv,
    pendingPool,
    pendingVer,
    dbInv,
    dbPool,
    dbVer,
    loadedInv,
    loadedVer,
    rollbackDetected,
    dupeDetected,
    relogCount,
    flushedMidSession,
    flushedOnLogout

memVars == <<phase, opsDone, memInv, memPool, memVer>>
pendingVars == <<pendingDirty, pendingInv, pendingPool, pendingVer>>
dbVars == <<dbInv, dbPool, dbVer>>
obsVars == <<loadedInv, loadedVer, rollbackDetected, dupeDetected, relogCount, flushedMidSession, flushedOnLogout>>
vars == <<memVars, pendingVars, dbVars, obsVars>>

Init ==
    /\ phase = "in_world"
    /\ opsDone = 0
    /\ memInv = InitInv
    /\ memPool = InitPool
    /\ memVer = 0
    /\ pendingDirty = FALSE
    /\ pendingInv = InitInv
    /\ pendingPool = InitPool
    /\ pendingVer = 0
    /\ dbInv = InitInv
    /\ dbPool = InitPool
    /\ dbVer = 0
    /\ loadedInv = InitInv
    /\ loadedVer = 0
    /\ rollbackDetected = FALSE
    /\ dupeDetected = FALSE
    /\ relogCount = 0
    /\ flushedMidSession = FALSE
    /\ flushedOnLogout = FALSE

(* MutateSpend: in-memory inventory/adena spend recorded into PendingHot. *)
MutateSpend ==
    /\ phase = "in_world"
    /\ opsDone < MaxOps
    /\ memInv > 0
    /\ memInv' = memInv - 1
    /\ memPool' = memPool + 1
    /\ memVer' = memVer + 1
    /\ opsDone' = opsDone + 1
    /\ pendingDirty' = TRUE
    /\ pendingInv' = memInv - 1
    /\ pendingPool' = memPool + 1
    /\ pendingVer' = memVer + 1
    /\ UNCHANGED <<phase, dbVars, obsVars>>

(* MutateGain: in-memory inventory/adena gain recorded into PendingHot. *)
MutateGain ==
    /\ phase = "in_world"
    /\ opsDone < MaxOps
    /\ memPool > 0
    /\ memInv' = memInv + 1
    /\ memPool' = memPool - 1
    /\ memVer' = memVer + 1
    /\ opsDone' = opsDone + 1
    /\ pendingDirty' = TRUE
    /\ pendingInv' = memInv + 1
    /\ pendingPool' = memPool - 1
    /\ pendingVer' = memVer + 1
    /\ UNCHANGED <<phase, dbVars, obsVars>>

(* FlushCheckpoint: mirrors flush_hot_wal / checkpoint (persistence.rs:4227-4252). *)
FlushCheckpoint ==
    /\ AllowAsyncFlush
    /\ pendingDirty
    /\ dbInv' = pendingInv
    /\ dbPool' = pendingPool
    /\ dbVer' = pendingVer
    /\ pendingDirty' = FALSE
    /\ flushedMidSession' = (flushedMidSession \/ phase = "in_world")
    /\ UNCHANGED <<memVars, pendingInv, pendingPool, pendingVer, loadedInv, loadedVer, rollbackDetected, dupeDetected, relogCount, flushedOnLogout>>

(* BeginLogout: mirrors on_logout / on_restart starting despawn_session_actor. *)
BeginLogout ==
    /\ phase = "in_world"
    /\ phase' = "logging_out"
    /\ UNCHANGED <<opsDone, memInv, memPool, memVer, pendingVars, dbVars, obsVars>>

(* FinishLogout: canonical flush barrier commits PendingHot before going offline. *)
FinishLogout ==
    /\ phase = "logging_out"
    /\ IF pendingDirty
       THEN /\ dbInv' = pendingInv
            /\ dbPool' = pendingPool
            /\ dbVer' = pendingVer
            /\ pendingDirty' = FALSE
            /\ flushedOnLogout' = TRUE
       ELSE /\ UNCHANGED <<dbVars, pendingDirty, flushedOnLogout>>
    /\ phase' = "offline"
    /\ UNCHANGED <<opsDone, memInv, memPool, memVer, pendingInv, pendingPool, pendingVer, loadedInv, loadedVer, rollbackDetected, dupeDetected, relogCount, flushedMidSession>>

(* BeginEnterWorld: immediate re-EnterWorld after logout. *)
BeginEnterWorld ==
    /\ phase = "offline"
    /\ relogCount < 2
    /\ phase' = "entering"
    /\ UNCHANGED <<opsDone, memInv, memPool, memVer, pendingVars, dbVars, obsVars>>

(* FinishEnterWorld: loads flushed DB (overlaying pending if present). *)
FinishEnterWorld ==
    /\ phase = "entering"
    /\ LET srcInv == IF pendingDirty THEN pendingInv ELSE dbInv
           srcPool == IF pendingDirty THEN pendingPool ELSE dbPool
           srcVer == IF pendingDirty THEN pendingVer ELSE dbVer
       IN /\ loadedInv' = srcInv
          /\ loadedVer' = srcVer
          /\ rollbackDetected' = (rollbackDetected \/ srcVer < memVer \/ srcInv # memInv)
          /\ dupeDetected' = (dupeDetected \/ srcInv + srcPool # TotalUnits \/ srcInv > memInv)
          /\ memInv' = srcInv
          /\ memPool' = srcPool
          /\ memVer' = srcVer
    /\ phase' = "in_world"
    /\ relogCount' = relogCount + 1
    /\ UNCHANGED <<opsDone, pendingVars, dbVars, flushedMidSession, flushedOnLogout>>

(* Done: terminal stuttering step after completing bounded ops and relogs. *)
Done ==
    /\ phase = "offline"
    /\ ~pendingDirty
    /\ relogCount >= 1
    /\ UNCHANGED vars

Next ==
    \/ MutateSpend
    \/ MutateGain
    \/ FlushCheckpoint
    \/ BeginLogout
    \/ FinishLogout
    \/ BeginEnterWorld
    \/ FinishEnterWorld
    \/ Done

Fairness ==
    /\ WF_vars(FlushCheckpoint)
    /\ WF_vars(FinishLogout)
    /\ WF_vars(FinishEnterWorld)

Spec == Init /\ [][Next]_vars /\ Fairness

(* ---- Invariants ---- *)

TypeOK ==
    /\ phase \in Phases
    /\ opsDone \in 0..MaxOps
    /\ memInv \in 0..(2 * TotalUnits)
    /\ memPool \in 0..(2 * TotalUnits)
    /\ memVer \in 0..MaxOps
    /\ pendingDirty \in BOOLEAN
    /\ pendingInv \in 0..(2 * TotalUnits)
    /\ pendingPool \in 0..(2 * TotalUnits)
    /\ pendingVer \in 0..MaxOps
    /\ dbInv \in 0..(2 * TotalUnits)
    /\ dbPool \in 0..(2 * TotalUnits)
    /\ dbVer \in 0..MaxOps
    /\ loadedInv \in 0..(2 * TotalUnits)
    /\ loadedVer \in 0..MaxOps
    /\ rollbackDetected \in BOOLEAN
    /\ dupeDetected \in BOOLEAN
    /\ relogCount \in 0..2
    /\ flushedMidSession \in BOOLEAN
    /\ flushedOnLogout \in BOOLEAN

NoInventoryRollbackOnFastRelog ==
    /\ ~rollbackDetected
    /\ (phase = "offline" => dbVer = memVer /\ dbInv = memInv)

NoItemDupeOnFastRelog ==
    /\ ~dupeDetected
    /\ (loadedInv <= TotalUnits)
    /\ (dbInv + dbPool = TotalUnits)

Conservation ==
    /\ memInv + memPool = TotalUnits
    /\ dbInv + dbPool = TotalUnits
    /\ (pendingDirty => pendingInv + pendingPool = TotalUnits)

(* ---- Liveness ---- *)

EventuallyTerminates ==
    (phase \in {"logging_out", "entering"} \/ pendingDirty)
        ~> (phase \in {"in_world", "offline"} /\ ~pendingDirty)

(* ---- Reach witnesses ---- *)

ReachedFastRelogAfterLogoutFlush ==
    relogCount >= 1 /\ flushedOnLogout /\ phase = "in_world"

ReachedMidSessionCheckpointAndRelog ==
    flushedMidSession /\ relogCount >= 1 /\ opsDone >= 1

ReachedMultipleOpsSpendAndGain ==
    opsDone = MaxOps /\ relogCount >= 1 /\ memVer = MaxOps

=============================================================================
