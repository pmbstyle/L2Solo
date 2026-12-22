------------------------- MODULE PlayerTradeCommit -------------------------
(*
 * Clean-room TLA+ specification for L2Solo two-player atomic trade settlement.
 *
 * Source read at 36ab0e5c8:
 * - crates/l2-server/src/game_server/trade.rs (lines 70-1028):
 *     ActiveTrade, trade_pair_live (177-215), cancel_trade_pair (226-237),
 *     on_session_removed (258-294), tick_trades (438-475),
 *     on_add_trade_item (691-811), on_trade_done (815-1027).
 * - crates/l2-server/src/persistence.rs (lines 13529-13897):
 *     settle_player_trade (TransactionBehavior::Immediate atomic swap with
 *     ItemChanged / SlotsFull / WeightLimit / StackOverflow rollback).
 *
 * Model scope and assumptions:
 * - Models a single opened two-player trade between Players = {"A", "B"}
 *   trading one homogeneous stackable unit count (e.g. adena/stackable item)
 *   with integer capacities CapA, CapB representing combined bag/stack/weight
 *   limits.
 * - Explicitly out of scope:
 *     * one-sided player-to-bot trade branch (trade.rs:841-921)
 *     * pet-control-item and hero-weapon checks (trade.rs:947-969, 990-1000)
 *     * max(max_load, current_load) over-capacity give-away relaxation
 *       (abstracted into static CapA/CapB limits)
 *     * Rust fixed integer widths / overflow vs unbounded mathematical integers
 *     * durability / crash recovery after tx.commit() and clock skew
 * - GameRuntime handles Cancel, Disconnect, and TickSweep sequentially on
 *   WorldState, so those actions do not interleave inside an active
 *   settle_player_trade call (`~settling` guard).
 * - LeaveRange models any condition breaking trade_pair_live (moving out of
 *   range, dying, or entering store mode). It is allowed both before and
 *   during `settling` so CanSettle's `PairLive` guard is exercised even after
 *   Confirm's initial live check.
 * - persistence.rs::settle_player_trade executes under store.lock() and a
 *   SQLite TransactionBehavior::Immediate transaction, so all reads, capacity
 *   checks, removals, deliveries, and tx.commit() take effect atomically in
 *   SettleCommit or roll back with zero balance mutation in SettleRollback.
 * - ExternalMutate models a competing change to an offered item before the
 *   IMMEDIATE lock is acquired (decrementing balance and flagging itemDirty).
 *   ExternalDebit models a competing balance debit without flagging itemDirty
 *   (stale snapshot) so CanSettle's `offer[p] <= balance[p]` guard is
 *   independently verified.
 * - Weak fairness holds on server settlement/sweep actions (SettleCommit,
 *   SettleRollback, TickSweep); players are not forced to confirm or cancel.
 *)
EXTENDS Integers

CONSTANTS
    InitA,
    InitB,
    MaxOffer,
    CapA,
    CapB,
    AllowExtMut,
    AllowUnlive

Players == {"A", "B"}
Other(p) == IF p = "A" THEN "B" ELSE "A"

VARIABLES
    active,
    connected,
    confirmed,
    offer,
    balance,
    itemDirty,
    extRemoved,
    inRange,
    settling,
    commitCount,
    offerLocked,
    lockedOffer,
    committedValid,
    enteredSettlingLive,
    outcome

playerVars == <<active, connected, confirmed, offer, balance, itemDirty, extRemoved, outcome>>
pairVars == <<inRange, settling, commitCount, offerLocked, lockedOffer, committedValid, enteredSettlingLive>>
vars == <<playerVars, pairVars>>

PairLive ==
    /\ active["A"]
    /\ active["B"]
    /\ connected["A"]
    /\ connected["B"]
    /\ inRange

CanSettle ==
    /\ PairLive
    /\ ~itemDirty["A"]
    /\ ~itemDirty["B"]
    /\ offer["A"] <= balance["A"]
    /\ offer["B"] <= balance["B"]
    /\ balance["A"] - offer["A"] + offer["B"] <= CapA
    /\ balance["B"] - offer["B"] + offer["A"] <= CapB

Init ==
    /\ active = [p \in Players |-> TRUE]
    /\ connected = [p \in Players |-> TRUE]
    /\ confirmed = [p \in Players |-> FALSE]
    /\ offer = [p \in Players |-> 0]
    /\ balance = [p \in Players |-> IF p = "A" THEN InitA ELSE InitB]
    /\ itemDirty = [p \in Players |-> FALSE]
    /\ extRemoved = [p \in Players |-> 0]
    /\ inRange = TRUE
    /\ settling = FALSE
    /\ commitCount = 0
    /\ offerLocked = FALSE
    /\ lockedOffer = [p \in Players |-> 0]
    /\ committedValid = TRUE
    /\ enteredSettlingLive = TRUE
    /\ outcome = [p \in Players |-> "none"]

(* AddOffer(p): mirrors trade.rs:691-811; blocked once either side confirmed (731-740). *)
AddOffer(p) ==
    /\ active[p]
    /\ active[Other(p)]
    /\ connected[p]
    /\ connected[Other(p)]
    /\ inRange
    /\ ~settling
    /\ ~confirmed[p]
    /\ ~confirmed[Other(p)]
    /\ offer[p] < MaxOffer
    /\ offer[p] < balance[p]
    /\ offer' = [offer EXCEPT ![p] = @ + 1]
    /\ UNCHANGED <<active, connected, confirmed, balance, itemDirty, extRemoved, outcome, pairVars>>

(* Confirm(p): mirrors trade.rs:815-945 (first confirm locks offers, second enters settlement). *)
Confirm(p) ==
    /\ active[p]
    /\ connected[p]
    /\ ~confirmed[p]
    /\ ~settling
    /\ IF ~PairLive
       THEN /\ active' = [q \in Players |-> FALSE]
            /\ outcome' = [q \in Players |-> "cancelled"]
            /\ UNCHANGED <<connected, confirmed, offer, balance, itemDirty, extRemoved, pairVars>>
       ELSE IF ~confirmed[Other(p)]
            THEN /\ confirmed' = [confirmed EXCEPT ![p] = TRUE]
                 /\ offerLocked' = TRUE
                 /\ lockedOffer' = offer
                 /\ UNCHANGED <<active, connected, offer, balance, itemDirty, extRemoved, outcome, inRange, settling, commitCount, committedValid, enteredSettlingLive>>
            ELSE /\ confirmed' = [confirmed EXCEPT ![p] = TRUE]
                 /\ settling' = TRUE
                 /\ enteredSettlingLive' = PairLive
                 /\ UNCHANGED <<active, connected, offer, balance, itemDirty, extRemoved, outcome, inRange, commitCount, offerLocked, lockedOffer, committedValid>>

(* SettleCommit: mirrors persistence.rs:13529-13896 atomic IMMEDIATE commit path. *)
SettleCommit ==
    /\ settling
    /\ CanSettle
    /\ balance' = [p \in Players |-> balance[p] - offer[p] + offer[Other(p)]]
    /\ active' = [p \in Players |-> FALSE]
    /\ outcome' = [p \in Players |-> "committed"]
    /\ settling' = FALSE
    /\ commitCount' = commitCount + 1
    /\ committedValid' = (
            /\ PairLive
            /\ ~itemDirty["A"]
            /\ ~itemDirty["B"]
            /\ offer["A"] <= balance["A"]
            /\ offer["B"] <= balance["B"]
            /\ balance["A"] - offer["A"] + offer["B"] <= CapA
            /\ balance["B"] - offer["B"] + offer["A"] <= CapB
       )
    /\ UNCHANGED <<connected, confirmed, offer, itemDirty, extRemoved, inRange, offerLocked, lockedOffer, enteredSettlingLive>>

(* SettleRollback: mirrors persistence.rs:13529-13896 rollback on ItemChanged/capacity failure. *)
SettleRollback ==
    /\ settling
    /\ ~CanSettle
    /\ active' = [p \in Players |-> FALSE]
    /\ outcome' = [p \in Players |-> "cancelled"]
    /\ settling' = FALSE
    /\ UNCHANGED <<connected, confirmed, offer, balance, itemDirty, extRemoved, inRange, commitCount, offerLocked, lockedOffer, committedValid, enteredSettlingLive>>

(* Cancel(p): mirrors TradeDone(0) -> cancel_trade_pair (trade.rs:833-836). *)
Cancel(p) ==
    /\ active[p]
    /\ connected[p]
    /\ ~settling
    /\ active' = [q \in Players |-> FALSE]
    /\ outcome' = [q \in Players |-> "cancelled"]
    /\ UNCHANGED <<connected, confirmed, offer, balance, itemDirty, extRemoved, pairVars>>

(* Disconnect(p): mirrors on_session_removed (trade.rs:258-294). *)
Disconnect(p) ==
    /\ active[p]
    /\ connected[p]
    /\ ~settling
    /\ connected' = [connected EXCEPT ![p] = FALSE]
    /\ active' = [q \in Players |-> FALSE]
    /\ outcome' = [q \in Players |-> "cancelled"]
    /\ UNCHANGED <<confirmed, offer, balance, itemDirty, extRemoved, pairVars>>

(* LeaveRange: mirrors moving out of TRADE_RANGE / dying / store mode (trade.rs:208-214). *)
LeaveRange ==
    /\ AllowUnlive
    /\ inRange
    /\ active["A"]
    /\ active["B"]
    /\ inRange' = FALSE
    /\ UNCHANGED <<playerVars, settling, commitCount, offerLocked, lockedOffer, committedValid, enteredSettlingLive>>

(* ExternalMutate(p): competing change to offered item before IMMEDIATE tx starts. *)
ExternalMutate(p) ==
    /\ AllowExtMut
    /\ extRemoved[p] = 0
    /\ ~itemDirty[p]
    /\ active[p]
    /\ offer[p] > 0
    /\ balance[p] > 0
    /\ commitCount = 0
    /\ ~settling
    /\ balance' = [balance EXCEPT ![p] = @ - 1]
    /\ itemDirty' = [itemDirty EXCEPT ![p] = TRUE]
    /\ extRemoved' = [extRemoved EXCEPT ![p] = @ + 1]
    /\ UNCHANGED <<active, connected, confirmed, offer, outcome, pairVars>>

(* ExternalDebit(p): competing balance debit without itemDirty flag (stale snapshot). *)
ExternalDebit(p) ==
    /\ AllowExtMut
    /\ extRemoved[p] = 0
    /\ ~itemDirty[p]
    /\ active[p]
    /\ offer[p] > 0
    /\ balance[p] > 0
    /\ commitCount = 0
    /\ ~settling
    /\ balance' = [balance EXCEPT ![p] = @ - 1]
    /\ extRemoved' = [extRemoved EXCEPT ![p] = @ + 1]
    /\ UNCHANGED <<active, connected, confirmed, offer, itemDirty, outcome, pairVars>>

(* TickSweep: mirrors tick_trades cancelling dead/inconsistent pair (trade.rs:438-475). *)
TickSweep ==
    /\ ~settling
    /\ (active["A"] \/ active["B"])
    /\ ~PairLive
    /\ active' = [p \in Players |-> FALSE]
    /\ outcome' = [p \in Players |-> "cancelled"]
    /\ UNCHANGED <<connected, confirmed, offer, balance, itemDirty, extRemoved, pairVars>>

(* Done: terminal stuttering step once both sides reached committed or cancelled. *)
Done ==
    /\ outcome["A"] # "none"
    /\ outcome["B"] # "none"
    /\ ~active["A"]
    /\ ~active["B"]
    /\ ~settling
    /\ UNCHANGED vars

Next ==
    \/ \E p \in Players : AddOffer(p)
    \/ \E p \in Players : Confirm(p)
    \/ SettleCommit
    \/ SettleRollback
    \/ \E p \in Players : Cancel(p)
    \/ \E p \in Players : Disconnect(p)
    \/ LeaveRange
    \/ \E p \in Players : ExternalMutate(p)
    \/ \E p \in Players : ExternalDebit(p)
    \/ TickSweep
    \/ Done

Fairness ==
    /\ WF_vars(SettleCommit)
    /\ WF_vars(SettleRollback)
    /\ WF_vars(TickSweep)

Spec == Init /\ [][Next]_vars /\ Fairness

(* ---- Invariants ---- *)

TypeOK ==
    /\ active \in [Players -> BOOLEAN]
    /\ connected \in [Players -> BOOLEAN]
    /\ confirmed \in [Players -> BOOLEAN]
    /\ offer \in [Players -> 0..MaxOffer]
    /\ balance \in [Players -> 0..(InitA + InitB)]
    /\ itemDirty \in [Players -> BOOLEAN]
    /\ extRemoved \in [Players -> 0..1]
    /\ inRange \in BOOLEAN
    /\ settling \in BOOLEAN
    /\ commitCount \in 0..2
    /\ offerLocked \in BOOLEAN
    /\ lockedOffer \in [Players -> 0..MaxOffer]
    /\ committedValid \in BOOLEAN
    /\ enteredSettlingLive \in BOOLEAN
    /\ outcome \in [Players -> {"none", "committed", "cancelled"}]

Conservation ==
    balance["A"] + balance["B"] = InitA + InitB - extRemoved["A"] - extRemoved["B"]

NoNegativeBalance ==
    balance["A"] >= 0 /\ balance["B"] >= 0

NoPartialCommit ==
    /\ (outcome["A"] = "committed" <=> outcome["B"] = "committed")
    /\ (commitCount = 0 =>
            /\ balance["A"] = InitA - extRemoved["A"]
            /\ balance["B"] = InitB - extRemoved["B"])
    /\ (commitCount = 1 =>
            /\ balance["A"] = InitA - extRemoved["A"] - offer["A"] + offer["B"]
            /\ balance["B"] = InitB - extRemoved["B"] - offer["B"] + offer["A"])

NoDoubleCommit ==
    commitCount <= 1

MutualOutcomeConsistency ==
    /\ ((outcome["A"] # "none" \/ outcome["B"] # "none") => outcome["A"] = outcome["B"])
    /\ ((outcome["A"] # "none") => (~active["A"] /\ ~active["B"] /\ ~settling))

OfferLockedAfterConfirm ==
    offerLocked => offer = lockedOffer

CommittedUnderValidState ==
    /\ committedValid
    /\ enteredSettlingLive

(* ---- Liveness ---- *)

EventuallyTerminates ==
    (settling \/ ~PairLive \/ outcome["A"] # "none" \/ outcome["B"] # "none")
        ~> (outcome["A"] # "none" /\ outcome["B"] # "none" /\ ~active["A"] /\ ~active["B"] /\ ~settling)

(* ---- Reach witnesses ---- *)

CommittedBothSides ==
    outcome["A"] = "committed" /\ outcome["B"] = "committed" /\ offer["A"] > 0 /\ offer["B"] > 0

CancelledAfterOneConfirm ==
    outcome["A"] = "cancelled" /\ outcome["B"] = "cancelled"
        /\ connected["A"] /\ connected["B"]
        /\ ((confirmed["A"] /\ ~confirmed["B"]) \/ (confirmed["B"] /\ ~confirmed["A"]))

DisconnectedAfterOneConfirm ==
    outcome["A"] = "cancelled" /\ outcome["B"] = "cancelled"
        /\ ((confirmed["A"] /\ ~confirmed["B"] /\ ~connected["B"])
            \/ (confirmed["B"] /\ ~confirmed["A"] /\ ~connected["A"]))

RolledBackOnItemChange ==
    outcome["A"] = "cancelled" /\ outcome["B"] = "cancelled"
        /\ confirmed["A"] /\ confirmed["B"]
        /\ (itemDirty["A"] \/ itemDirty["B"])

RolledBackOnCapacity ==
    outcome["A"] = "cancelled" /\ outcome["B"] = "cancelled"
        /\ confirmed["A"] /\ confirmed["B"]
        /\ ~itemDirty["A"] /\ ~itemDirty["B"]
        /\ offer["A"] <= balance["A"] /\ offer["B"] <= balance["B"]
        /\ (balance["A"] - offer["A"] + offer["B"] > CapA
            \/ balance["B"] - offer["B"] + offer["A"] > CapB)

=============================================================================
