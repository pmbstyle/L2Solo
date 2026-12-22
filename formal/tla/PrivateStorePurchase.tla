------------------------- MODULE PrivateStorePurchase -------------------------
(*
 * Clean-room TLA+ specification for player private sell/buy stores under
 * concurrent purchases, close, store-type switch, and merchant disconnect.
 *
 * Source read at ae3cc1245:
 * - crates/l2-server/src/game_server/private_store.rs:
 *     clear_viewer_windows (221-233), quit_sell_store (284-311),
 *     on_private_store_manage_sell (315-367),
 *     on_private_store_list_sell (496-642),
 *     on_private_store_quit_sell (645-655),
 *     on_interact_with_private_store (658-849),
 *     on_private_store_manage_buy (852-903),
 *     on_private_store_list_buy (969-1133),
 *     on_private_store_quit_buy (1136-1162),
 *     on_private_store_sell (1165-1428),
 *     on_private_store_buy (1431-1697).
 * - crates/l2-server/src/persistence.rs:
 *     buy_items_from_live_private_store_with_cap (13188-13570+).
 * - crates/l2-server/src/game_server/session.rs (line 209):
 *     clear_viewer_windows called on merchant despawn_session_actor.
 *
 * Source gaps documented (model keeps the canonical safety contract):
 * - private_store.rs:1638-1652: on_private_store_buy decrements line.count
 *   on a partial sale WITHOUT incrementing st.revision (contrast with
 *   on_private_store_sell at line 1387 which increments st.revision). A stale
 *   viewer holding the old active_merchant_trade.revision passes the revision
 *   check at line 1536 and can buy remaining stock (blocked only if
 *   amount > line.count at line 1573).
 * - private_store.rs:356-365 and 892-901: switching store type resets
 *   revision to 0, so the next list_* assigns revision 1 (matching an earlier
 *   store's revision 1). Safety currently relies on clear_viewer_windows
 *   (lines 339, 875) plus store_type checks (lines 1259, 1534-1535).
 * - private_store.rs:1272-1371: on_private_store_sell releases store.lock()
 *   between checking pet locks (1282) and calling
 *   buy_items_from_live_private_store_with_cap (1364), which passes false for
 *   the pet-lock flag at persistence.rs:13322. Safe under single-threaded
 *   WorldState, fragile if handlers run concurrently.
 *
 * Model scope and assumptions:
 * - Models Merchant "M" and Customers = {"C1", "C2"} trading one stackable
 *   item at unit Price (CONSTANT).
 * - Single-threaded WorldState prevents CloseStore, SwitchToBuyStore, and
 *   MerchantDisconnect from interleaving while pendingTx # "none", so
 *   viewerRev[c] # storeRev (along with insufficient funds/stock) is the
 *   reachable rollback trigger inside RollbackTrade.
 * - Explicitly out of scope:
 *     * bot private stores (private_store.rs:1214-1229, 1491-1507)
 *     * package_sale all-or-nothing multi-line bundles
 *     * inventory slot / weight caps (abstracted into non-negative balances)
 *     * Rust fixed integer widths / i32::MAX overflow vs mathematical integers
 * - Every committed purchase/sale executes atomically under store.lock() +
 *   SQLite TransactionBehavior::Immediate.
 * - Weak fairness holds on server commit/rollback settlement actions.
 *)
EXTENDS Integers

CONSTANTS
    InitItemM,
    InitItemC1,
    InitItemC2,
    InitAdenaM,
    InitAdenaC1,
    InitAdenaC2,
    Price,
    AllowSwitch,
    AllowDisconnect

Customers == {"C1", "C2"}
Participants == {"M", "C1", "C2"}
InitItems == InitItemM + InitItemC1 + InitItemC2
InitAdena == InitAdenaM + InitAdenaC1 + InitAdenaC2
StoreTypes == {"none", "sell", "buy"}

VARIABLES
    mConnected,
    storeType,
    storeRev,
    storeQty,
    adena,
    item,
    viewerMode,
    viewerRev,
    pendingTx,
    badPurchase,
    switchedStore,
    autoClosed,
    discCleared,
    rolledBackStale

merchantVars == <<mConnected, storeType, storeRev, storeQty>>
balanceVars == <<adena, item>>
viewerVars == <<viewerMode, viewerRev, pendingTx>>
flagVars == <<badPurchase, switchedStore, autoClosed, discCleared, rolledBackStale>>
vars == <<merchantVars, balanceVars, viewerVars, flagVars>>

CanSettle(c) ==
    /\ mConnected
    /\ viewerMode[c] \in {"sell", "buy"}
    /\ storeType = viewerMode[c]
    /\ viewerRev[c] = storeRev
    /\ storeQty >= 1
    /\ IF viewerMode[c] = "sell"
       THEN /\ adena[c] >= Price
            /\ item["M"] >= 1
       ELSE /\ adena["M"] >= Price
            /\ item[c] >= 1

Init ==
    /\ mConnected = TRUE
    /\ storeType = "sell"
    /\ storeRev = 1
    /\ storeQty = InitItemM
    /\ adena = [p \in Participants |->
            IF p = "M" THEN InitAdenaM
            ELSE IF p = "C1" THEN InitAdenaC1
            ELSE InitAdenaC2]
    /\ item = [p \in Participants |->
            IF p = "M" THEN InitItemM
            ELSE IF p = "C1" THEN InitItemC1
            ELSE InitItemC2]
    /\ viewerMode = [c \in Customers |-> "none"]
    /\ viewerRev = [c \in Customers |-> 0]
    /\ pendingTx = "none"
    /\ badPurchase = FALSE
    /\ switchedStore = FALSE
    /\ autoClosed = FALSE
    /\ discCleared = FALSE
    /\ rolledBackStale = FALSE

(* OpenViewer(c): mirrors on_interact_with_private_store (private_store.rs:658-849). *)
OpenViewer(c) ==
    /\ mConnected
    /\ storeType \in {"sell", "buy"}
    /\ storeQty > 0
    /\ viewerMode[c] = "none"
    /\ pendingTx = "none"
    /\ viewerMode' = [viewerMode EXCEPT ![c] = storeType]
    /\ viewerRev' = [viewerRev EXCEPT ![c] = storeRev]
    /\ UNCHANGED <<merchantVars, balanceVars, pendingTx, flagVars>>

(* RequestTrade(c): customer submits Buy (0x79) or Sell (0x96) request. *)
RequestTrade(c) ==
    /\ viewerMode[c] \in {"sell", "buy"}
    /\ pendingTx = "none"
    /\ pendingTx' = c
    /\ UNCHANGED <<merchantVars, balanceVars, viewerMode, viewerRev, flagVars>>

(* CommitTrade(c): mirrors atomic IMMEDIATE settlement (persistence.rs:13188+). *)
CommitTrade(c) ==
    /\ pendingTx = c
    /\ CanSettle(c)
    /\ badPurchase' = (badPurchase \/ viewerRev[c] # storeRev)
    /\ IF viewerMode[c] = "sell"
       THEN /\ adena' = [adena EXCEPT ![c] = @ - Price, !["M"] = @ + Price]
            /\ item' = [item EXCEPT !["M"] = @ - 1, ![c] = @ + 1]
       ELSE /\ adena' = [adena EXCEPT !["M"] = @ - Price, ![c] = @ + Price]
            /\ item' = [item EXCEPT ![c] = @ - 1, !["M"] = @ + 1]
    /\ storeQty' = storeQty - 1
    /\ storeRev' = storeRev + 1
    /\ IF storeQty - 1 = 0
       THEN /\ storeType' = "none"
            /\ viewerMode' = [q \in Customers |-> "none"]
            /\ viewerRev' = [q \in Customers |-> 0]
            /\ autoClosed' = TRUE
       ELSE /\ storeType' = storeType
            /\ viewerMode' = viewerMode
            /\ viewerRev' = viewerRev
            /\ autoClosed' = autoClosed
    /\ pendingTx' = "none"
    /\ UNCHANGED <<mConnected, switchedStore, discCleared, rolledBackStale>>

(* RollbackTrade(c): rejects stale revision, closed/switched store, or insufficient funds. *)
RollbackTrade(c) ==
    /\ pendingTx = c
    /\ ~CanSettle(c)
    /\ rolledBackStale' = (rolledBackStale \/ viewerRev[c] # storeRev)
    /\ pendingTx' = "none"
    /\ UNCHANGED <<merchantVars, balanceVars, viewerMode, viewerRev, badPurchase, switchedStore, autoClosed, discCleared>>

(* CloseStore: mirrors quit_sell_store / on_private_store_quit_buy. *)
CloseStore ==
    /\ mConnected
    /\ storeType \in {"sell", "buy"}
    /\ pendingTx = "none"
    /\ storeType' = "none"
    /\ storeQty' = 0
    /\ viewerMode' = [c \in Customers |-> "none"]
    /\ viewerRev' = [c \in Customers |-> 0]
    /\ UNCHANGED <<mConnected, storeRev, balanceVars, pendingTx, flagVars>>

(* SwitchToBuyStore: mirrors manage_buy + list_buy clearing viewers and bumping rev. *)
SwitchToBuyStore ==
    /\ AllowSwitch
    /\ mConnected
    /\ storeType = "sell"
    /\ pendingTx = "none"
    /\ adena["M"] >= Price
    /\ storeType' = "buy"
    /\ storeRev' = storeRev + 1
    /\ storeQty' = 1
    /\ viewerMode' = [c \in Customers |-> "none"]
    /\ viewerRev' = [c \in Customers |-> 0]
    /\ switchedStore' = TRUE
    /\ UNCHANGED <<mConnected, balanceVars, pendingTx, badPurchase, autoClosed, discCleared, rolledBackStale>>

(* MerchantDisconnect: mirrors despawn_session_actor calling clear_viewer_windows. *)
MerchantDisconnect ==
    /\ AllowDisconnect
    /\ mConnected
    /\ pendingTx = "none"
    /\ discCleared' = (discCleared \/ viewerMode["C1"] # "none" \/ viewerMode["C2"] # "none")
    /\ mConnected' = FALSE
    /\ storeType' = "none"
    /\ storeQty' = 0
    /\ viewerMode' = [c \in Customers |-> "none"]
    /\ viewerRev' = [c \in Customers |-> 0]
    /\ UNCHANGED <<storeRev, balanceVars, pendingTx, badPurchase, switchedStore, autoClosed, rolledBackStale>>

(* Done: terminal stuttering step when store is closed and no tx pending. *)
Done ==
    /\ storeType = "none"
    /\ pendingTx = "none"
    /\ viewerMode["C1"] = "none"
    /\ viewerMode["C2"] = "none"
    /\ UNCHANGED vars

Next ==
    \/ \E c \in Customers : OpenViewer(c)
    \/ \E c \in Customers : RequestTrade(c)
    \/ \E c \in Customers : CommitTrade(c)
    \/ \E c \in Customers : RollbackTrade(c)
    \/ CloseStore
    \/ SwitchToBuyStore
    \/ MerchantDisconnect
    \/ Done

Fairness ==
    /\ \A c \in Customers : WF_vars(CommitTrade(c))
    /\ \A c \in Customers : WF_vars(RollbackTrade(c))

Spec == Init /\ [][Next]_vars /\ Fairness

(* ---- Invariants ---- *)

TypeOK ==
    /\ mConnected \in BOOLEAN
    /\ storeType \in StoreTypes
    /\ storeRev \in 0..10
    /\ storeQty \in 0..InitItems
    /\ adena \in [Participants -> 0..InitAdena]
    /\ item \in [Participants -> 0..InitItems]
    /\ viewerMode \in [Customers -> {"none", "sell", "buy"}]
    /\ viewerRev \in [Customers -> 0..10]
    /\ pendingTx \in {"none", "C1", "C2"}
    /\ badPurchase \in BOOLEAN
    /\ switchedStore \in BOOLEAN
    /\ autoClosed \in BOOLEAN
    /\ discCleared \in BOOLEAN
    /\ rolledBackStale \in BOOLEAN

Conservation ==
    /\ adena["M"] + adena["C1"] + adena["C2"] = InitAdena
    /\ item["M"] + item["C1"] + item["C2"] = InitItems

NoNegativeBalance ==
    /\ adena["M"] >= 0
    /\ adena["C1"] >= 0
    /\ adena["C2"] >= 0
    /\ item["M"] >= 0
    /\ item["C1"] >= 0
    /\ item["C2"] >= 0

NoPurchaseAfterCloseOrSwitch ==
    /\ ~badPurchase
    /\ (storeType = "none" => (\A c \in Customers : viewerMode[c] = "none"))
    /\ (~mConnected => storeType = "none" /\ (\A c \in Customers : viewerMode[c] = "none"))

(* ---- Liveness ---- *)

EventuallyTerminates ==
    (pendingTx # "none") ~> (pendingTx = "none")

(* ---- Reach witnesses ---- *)

ReachedSellStoreFulfilled ==
    autoClosed /\ adena["M"] = InitAdenaM + InitItemM * Price

ReachedSwitchToBuyAndSold ==
    switchedStore /\ storeType = "none" /\ autoClosed

ReachedDisconnectClearedViewer ==
    discCleared /\ ~mConnected

ReachedStaleRevisionRollback ==
    rolledBackStale

=============================================================================
