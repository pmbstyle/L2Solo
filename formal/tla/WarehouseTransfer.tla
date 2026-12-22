------------------------- MODULE WarehouseTransfer -------------------------
(*
 * Clean-room TLA+ specification for L2Solo personal and clan warehouse
 * concurrent deposits, withdrawals, stack merges, and disconnects.
 *
 * Source read at ae3cc1245:
 * - crates/l2-server/src/game_server/warehouse.rs:
 *     is_warehouse_npc (198-235), handle_bypass_warehouse (238-467),
 *     on_warehouse_deposit (471-624), on_warehouse_withdraw (627-804).
 * - crates/l2-server/src/persistence.rs:
 *     tx_resolve_player_wh_owner (6151-6168), validate_wh_lines (6170-6186),
 *     tx_resolve_clan_wh_actor (6252-6286),
 *     tx_load_post_deposit_adena_rows (6288-6317),
 *     verify_wh_deposit_line (6319-6382),
 *     warehouse_deposit_batch (12051-12207),
 *     warehouse_withdraw_batch (12211-12471),
 *     clan_warehouse_deposit_batch (12490-12653),
 *     clan_warehouse_withdraw_batch (12658-12920+).
 * - crates/l2-server/src/game_server/session.rs (lines 71, 170):
 *     active_warehouse cleared on despawn_session_actor.
 *
 * Model scope and assumptions:
 * - Models two clan characters Players = {"L", "M"} where "L" is the clan
 *   leader (can deposit and withdraw from CWH) and "M" is a member with
 *   CLAN_PRIV_VIEW_WAREHOUSE (can deposit to CWH, cannot withdraw from CWH).
 * - Both share one clan warehouse (cwh) with leader-reserved floor Reserved,
 *   while personal warehouse (pwh) is modeled per shared account slot pool
 *   (in-scope abstraction: one homogeneous stackable item count plus Adena
 *   for deposit fees).
 * - Explicitly out of scope:
 *     * pet-control-item locks and hero-weapon trade restrictions
 *       (warehouse.rs:542-543; intentionally skipped on withdraw at 693-696
 *       due to separate AUTOINCREMENT spaces)
 *     * multi-line batch deposits/withdrawals with mixed stackable and
 *       non-stackable rows and per-row weight calculations
 *     * Rust fixed integer widths / i32::MAX overflow vs mathematical integers
 *     * durability / crash recovery after SQLite tx.commit()
 * - GameRuntime serializes handlers on WorldState and persistence.rs wraps
 *   every deposit/withdraw batch in store.lock() + SQLite
 *   TransactionBehavior::Immediate, flushing pending hot rows before reading
 *   balances and committing/rolling back atomically. TLA+ atomic actions
 *   therefore serialize each transaction directly without an extra lock
 *   variable.
 * - Request queues (opKind # "none") model two players ("L" and "M") issuing
 *   overlapping CWH operations before the IMMEDIATE transaction serializes
 *   them against live DB amounts (not stale open-window snapshots).
 * - Weak fairness holds on server commit/rollback/close steps; players are
 *   not forced to initiate transfers or disconnect.
 *)
EXTENDS Integers

CONSTANTS
    InitInvL,
    InitInvM,
    InitPwh,
    InitCwh,
    Reserved,
    InitAdenaL,
    InitAdenaM,
    Fee,
    MaxStack,
    CapInv,
    AllowRevoke

Players == {"L", "M"}
InitItems == InitInvL + InitInvM + InitPwh + InitCwh
InitAdena == InitAdenaL + InitAdenaM
Modes == {"none", "pwh_dep", "pwh_wd", "cwh_dep", "cwh_wd"}

VARIABLES
    connected,
    hasPriv,
    activeWh,
    opKind,
    opAmt,
    inv,
    adena,
    pwh,
    cwh,
    feePaid,
    cwhTxnCount,
    lastCommitValid,
    pwhDepSeen,
    pwhWdSeen,
    cwhMergeSeen,
    rolledBackReserved,
    rolledBackPriv,
    rolledBackFee,
    rolledBackStack,
    discWithOpenOp

sessionVars == <<connected, hasPriv, activeWh, opKind, opAmt>>
storageVars == <<inv, adena, pwh, cwh, feePaid>>
txnVars == <<cwhTxnCount, lastCommitValid, pwhDepSeen, pwhWdSeen, cwhMergeSeen, rolledBackReserved, rolledBackPriv, rolledBackFee, rolledBackStack, discWithOpenOp>>
vars == <<sessionVars, storageVars, txnVars>>

CanDeposit(p, kind, amt) ==
    /\ amt > 0
    /\ inv[p] >= amt
    /\ adena[p] >= Fee
    /\ IF kind = "pwh_dep"
       THEN pwh + amt <= MaxStack
       ELSE /\ kind = "cwh_dep"
            /\ hasPriv[p]
            /\ cwh + amt <= MaxStack

CanWithdraw(p, kind, amt) ==
    /\ amt > 0
    /\ inv[p] + amt <= CapInv
    /\ inv[p] + amt <= MaxStack
    /\ IF kind = "pwh_wd"
       THEN pwh >= amt
       ELSE /\ kind = "cwh_wd"
            /\ hasPriv[p]
            /\ p = "L"
            /\ cwh - amt >= Reserved

Init ==
    /\ connected = [p \in Players |-> TRUE]
    /\ hasPriv = [p \in Players |-> TRUE]
    /\ activeWh = [p \in Players |-> "none"]
    /\ opKind = [p \in Players |-> "none"]
    /\ opAmt = [p \in Players |-> 0]
    /\ inv = [p \in Players |-> IF p = "L" THEN InitInvL ELSE InitInvM]
    /\ adena = [p \in Players |-> IF p = "L" THEN InitAdenaL ELSE InitAdenaM]
    /\ pwh = InitPwh
    /\ cwh = InitCwh
    /\ feePaid = 0
    /\ cwhTxnCount = 0
    /\ lastCommitValid = TRUE
    /\ pwhDepSeen = FALSE
    /\ pwhWdSeen = FALSE
    /\ cwhMergeSeen = FALSE
    /\ rolledBackReserved = FALSE
    /\ rolledBackPriv = FALSE
    /\ rolledBackFee = FALSE
    /\ rolledBackStack = FALSE
    /\ discWithOpenOp = FALSE

(* OpenWh(p, m): mirrors handle_bypass_warehouse (warehouse.rs:238-467). *)
OpenWh(p, m) ==
    /\ connected[p]
    /\ activeWh[p] = "none"
    /\ opKind[p] = "none"
    /\ m \in {"pwh_dep", "pwh_wd", "cwh_dep", "cwh_wd"}
    /\ (m \in {"cwh_dep", "cwh_wd"} => hasPriv[p])
    /\ (m = "cwh_wd" => p = "L")
    /\ activeWh' = [activeWh EXCEPT ![p] = m]
    /\ UNCHANGED <<connected, hasPriv, opKind, opAmt, storageVars, txnVars>>

(* QueueDeposit(p): mirrors opcode 0x31 accepted into handler queue. *)
QueueDeposit(p) ==
    /\ connected[p]
    /\ activeWh[p] \in {"pwh_dep", "cwh_dep"}
    /\ opKind[p] = "none"
    /\ inv[p] > 0
    /\ opKind' = [opKind EXCEPT ![p] = activeWh[p]]
    /\ opAmt' = [opAmt EXCEPT ![p] = 1]
    /\ UNCHANGED <<connected, hasPriv, activeWh, storageVars, txnVars>>

(* QueueWithdraw(p): mirrors opcode 0x32 accepted into handler queue. *)
QueueWithdraw(p) ==
    /\ connected[p]
    /\ activeWh[p] \in {"pwh_wd", "cwh_wd"}
    /\ opKind[p] = "none"
    /\ (IF activeWh[p] = "pwh_wd" THEN pwh > 0 ELSE cwh > 0)
    /\ opKind' = [opKind EXCEPT ![p] = activeWh[p]]
    /\ opAmt' = [opAmt EXCEPT ![p] = 1]
    /\ UNCHANGED <<connected, hasPriv, activeWh, storageVars, txnVars>>

(* CommitDeposit(p): mirrors warehouse_deposit_batch / clan_warehouse_deposit_batch. *)
CommitDeposit(p) ==
    /\ opKind[p] \in {"pwh_dep", "cwh_dep"}
    /\ CanDeposit(p, opKind[p], opAmt[p])
    /\ inv' = [inv EXCEPT ![p] = @ - opAmt[p]]
    /\ adena' = [adena EXCEPT ![p] = @ - Fee]
    /\ feePaid' = feePaid + Fee
    /\ IF opKind[p] = "pwh_dep"
       THEN /\ pwh' = pwh + opAmt[p]
            /\ cwh' = cwh
            /\ pwhDepSeen' = TRUE
            /\ cwhMergeSeen' = cwhMergeSeen
            /\ cwhTxnCount' = cwhTxnCount
       ELSE /\ cwh' = cwh + opAmt[p]
            /\ pwh' = pwh
            /\ pwhDepSeen' = pwhDepSeen
            /\ cwhMergeSeen' = (cwhMergeSeen \/ cwh > 0)
            /\ cwhTxnCount' = IF cwhTxnCount < 2 THEN cwhTxnCount + 1 ELSE cwhTxnCount
    /\ lastCommitValid' = (
            /\ inv[p] >= opAmt[p]
            /\ adena[p] >= Fee
            /\ (opKind[p] = "cwh_dep" => (hasPriv[p] /\ cwh + opAmt[p] <= MaxStack))
            /\ (opKind[p] = "pwh_dep" => pwh + opAmt[p] <= MaxStack)
       )
    /\ opKind' = [opKind EXCEPT ![p] = "none"]
    /\ opAmt' = [opAmt EXCEPT ![p] = 0]
    /\ UNCHANGED <<connected, hasPriv, activeWh, pwhWdSeen, rolledBackReserved, rolledBackPriv, rolledBackFee, rolledBackStack, discWithOpenOp>>

(* RollbackDeposit(p): IMMEDIATE tx aborts cleanly with zero state mutation. *)
RollbackDeposit(p) ==
    /\ opKind[p] \in {"pwh_dep", "cwh_dep"}
    /\ ~CanDeposit(p, opKind[p], opAmt[p])
    /\ rolledBackPriv' = (rolledBackPriv \/ (opKind[p] = "cwh_dep" /\ ~hasPriv[p]))
    /\ rolledBackFee' = (rolledBackFee \/ adena[p] < Fee)
    /\ rolledBackStack' = (
            rolledBackStack
            \/ (opKind[p] = "pwh_dep" /\ pwh + opAmt[p] > MaxStack)
            \/ (opKind[p] = "cwh_dep" /\ cwh + opAmt[p] > MaxStack)
       )
    /\ opKind' = [opKind EXCEPT ![p] = "none"]
    /\ opAmt' = [opAmt EXCEPT ![p] = 0]
    /\ UNCHANGED <<connected, hasPriv, activeWh, storageVars, cwhTxnCount, lastCommitValid, pwhDepSeen, pwhWdSeen, cwhMergeSeen, rolledBackReserved, discWithOpenOp>>

(* CommitWithdraw(p): mirrors warehouse_withdraw_batch / clan_warehouse_withdraw_batch. *)
CommitWithdraw(p) ==
    /\ opKind[p] \in {"pwh_wd", "cwh_wd"}
    /\ CanWithdraw(p, opKind[p], opAmt[p])
    /\ inv' = [inv EXCEPT ![p] = @ + opAmt[p]]
    /\ IF opKind[p] = "pwh_wd"
       THEN /\ pwh' = pwh - opAmt[p]
            /\ cwh' = cwh
            /\ pwhWdSeen' = TRUE
            /\ cwhTxnCount' = cwhTxnCount
       ELSE /\ cwh' = cwh - opAmt[p]
            /\ pwh' = pwh
            /\ pwhWdSeen' = pwhWdSeen
            /\ cwhTxnCount' = IF cwhTxnCount < 2 THEN cwhTxnCount + 1 ELSE cwhTxnCount
    /\ lastCommitValid' = (
            /\ inv[p] + opAmt[p] <= CapInv
            /\ inv[p] + opAmt[p] <= MaxStack
            /\ (opKind[p] = "pwh_wd" => pwh >= opAmt[p])
            /\ (opKind[p] = "cwh_wd" => (hasPriv[p] /\ p = "L" /\ cwh - opAmt[p] >= Reserved))
       )
    /\ opKind' = [opKind EXCEPT ![p] = "none"]
    /\ opAmt' = [opAmt EXCEPT ![p] = 0]
    /\ UNCHANGED <<connected, hasPriv, activeWh, adena, feePaid, pwhDepSeen, cwhMergeSeen, rolledBackReserved, rolledBackPriv, rolledBackFee, rolledBackStack, discWithOpenOp>>

(* RollbackWithdraw(p): IMMEDIATE tx aborts on reserved/priv/cap/stock failure. *)
RollbackWithdraw(p) ==
    /\ opKind[p] \in {"pwh_wd", "cwh_wd"}
    /\ ~CanWithdraw(p, opKind[p], opAmt[p])
    /\ rolledBackReserved' = (rolledBackReserved \/ (opKind[p] = "cwh_wd" /\ cwh - opAmt[p] < Reserved))
    /\ rolledBackPriv' = (rolledBackPriv \/ (opKind[p] = "cwh_wd" /\ ~hasPriv[p]))
    /\ opKind' = [opKind EXCEPT ![p] = "none"]
    /\ opAmt' = [opAmt EXCEPT ![p] = 0]
    /\ UNCHANGED <<connected, hasPriv, activeWh, storageVars, cwhTxnCount, lastCommitValid, pwhDepSeen, pwhWdSeen, cwhMergeSeen, rolledBackFee, rolledBackStack, discWithOpenOp>>

(* CloseWh(p): player closes window when no op is pending. *)
CloseWh(p) ==
    /\ activeWh[p] # "none"
    /\ opKind[p] = "none"
    /\ activeWh' = [activeWh EXCEPT ![p] = "none"]
    /\ UNCHANGED <<connected, hasPriv, opKind, opAmt, storageVars, txnVars>>

(* Disconnect(p): mirrors despawn_session_actor (session.rs:71, 170). *)
Disconnect(p) ==
    /\ connected[p]
    /\ connected' = [connected EXCEPT ![p] = FALSE]
    /\ activeWh' = [activeWh EXCEPT ![p] = "none"]
    /\ discWithOpenOp' = (discWithOpenOp \/ opKind[p] # "none")
    /\ opKind' = [opKind EXCEPT ![p] = "none"]
    /\ opAmt' = [opAmt EXCEPT ![p] = 0]
    /\ UNCHANGED <<hasPriv, storageVars, cwhTxnCount, lastCommitValid, pwhDepSeen, pwhWdSeen, cwhMergeSeen, rolledBackReserved, rolledBackPriv, rolledBackFee, rolledBackStack>>

(* RevokePriv(p): models clan privilege change or clan leave before tx commit. *)
RevokePriv(p) ==
    /\ AllowRevoke
    /\ hasPriv[p]
    /\ opKind[p] \in {"cwh_dep", "cwh_wd"}
    /\ hasPriv' = [hasPriv EXCEPT ![p] = FALSE]
    /\ UNCHANGED <<connected, activeWh, opKind, opAmt, storageVars, txnVars>>

(* Done: terminal stuttering step when both players disconnected. *)
Done ==
    /\ ~connected["L"]
    /\ ~connected["M"]
    /\ opKind["L"] = "none"
    /\ opKind["M"] = "none"
    /\ UNCHANGED vars

Next ==
    \/ \E p \in Players, m \in Modes : OpenWh(p, m)
    \/ \E p \in Players : QueueDeposit(p)
    \/ \E p \in Players : QueueWithdraw(p)
    \/ \E p \in Players : CommitDeposit(p)
    \/ \E p \in Players : RollbackDeposit(p)
    \/ \E p \in Players : CommitWithdraw(p)
    \/ \E p \in Players : RollbackWithdraw(p)
    \/ \E p \in Players : CloseWh(p)
    \/ \E p \in Players : Disconnect(p)
    \/ \E p \in Players : RevokePriv(p)
    \/ Done

Fairness ==
    /\ \A p \in Players : WF_vars(CommitDeposit(p))
    /\ \A p \in Players : WF_vars(RollbackDeposit(p))
    /\ \A p \in Players : WF_vars(CommitWithdraw(p))
    /\ \A p \in Players : WF_vars(RollbackWithdraw(p))

Spec == Init /\ [][Next]_vars /\ Fairness

(* ---- Invariants ---- *)

TypeOK ==
    /\ connected \in [Players -> BOOLEAN]
    /\ hasPriv \in [Players -> BOOLEAN]
    /\ activeWh \in [Players -> Modes]
    /\ opKind \in [Players -> Modes]
    /\ opAmt \in [Players -> 0..1]
    /\ inv \in [Players -> 0..InitItems]
    /\ adena \in [Players -> 0..InitAdena]
    /\ pwh \in 0..InitItems
    /\ cwh \in 0..InitItems
    /\ feePaid \in 0..InitAdena
    /\ cwhTxnCount \in 0..2
    /\ lastCommitValid \in BOOLEAN
    /\ pwhDepSeen \in BOOLEAN
    /\ pwhWdSeen \in BOOLEAN
    /\ cwhMergeSeen \in BOOLEAN
    /\ rolledBackReserved \in BOOLEAN
    /\ rolledBackPriv \in BOOLEAN
    /\ rolledBackFee \in BOOLEAN
    /\ rolledBackStack \in BOOLEAN
    /\ discWithOpenOp \in BOOLEAN

Conservation ==
    /\ inv["L"] + inv["M"] + pwh + cwh = InitItems
    /\ adena["L"] + adena["M"] + feePaid = InitAdena

NoNegativeCount ==
    /\ inv["L"] >= 0
    /\ inv["M"] >= 0
    /\ pwh >= 0
    /\ cwh >= 0
    /\ cwh >= Reserved
    /\ adena["L"] >= 0
    /\ adena["M"] >= 0

NoDupeOnConcurrentCwh ==
    /\ lastCommitValid
    /\ (\A p \in Players : ~connected[p] => (activeWh[p] = "none" /\ opKind[p] = "none"))

(* ---- Liveness ---- *)

EventuallyTerminates ==
    \A p \in Players : (opKind[p] # "none") ~> (opKind[p] = "none")

(* ---- Reach witnesses ---- *)

ReachedPersonalDepositAndWithdraw ==
    pwhDepSeen /\ pwhWdSeen /\ feePaid >= Fee

ReachedCwhStackMerge ==
    cwhMergeSeen /\ cwhTxnCount >= 2

ReachedReservedRollback ==
    rolledBackReserved

ReachedPrivRevokedRollback ==
    rolledBackPriv

ReachedInsufficientFeeRollback ==
    rolledBackFee

ReachedStackCapRollback ==
    rolledBackStack

ReachedDisconnectWithOpenOp ==
    discWithOpenOp

=============================================================================
