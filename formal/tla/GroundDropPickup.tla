------------------------- MODULE GroundDropPickup -------------------------
(*
 * Clean-room TLA+ specification for ground item drop, concurrent multi-player
 * pickup, eviction/decay, and disconnect handling.
 *
 * Source read at ae3cc1245:
 * - crates/l2-server/src/game_server/ground_items.rs:
 *     GroundItemWorld (68-200), spawn_with_pet_data (136-195),
 *     delete_ground_item_for_viewers (202-219),
 *     spawn_ground_item_and_notify_with_pet (256-314),
 *     on_drop_item (401-532), on_pickup_request (534-644),
 *     tick_ground_pickups (647-708), execute_pickup_now (710-978).
 * - crates/l2-server/src/game_server/session.rs (line 162):
 *     pickup_approach cleared on despawn_session_actor.
 *
 * Source gaps documented (model keeps the canonical safety contract):
 * - ground_items.rs:3-5, 150-175: no time-based decay timer exists yet in
 *   l2-server; GroundItemWorld instead evicts the oldest entry when
 *   items.len() >= MAX_GROUND_ITEMS (8192). DecayItem models eviction/decay
 *   removing the entry and clearing it for viewers.
 * - ground_items.rs:832-959: execute_pickup_now checks capacity under
 *   store.lock() (832-891), drops store.lock(), inspects ground_items (907),
 *   re-acquires store.lock() for add_item_with_pet_data (910-935, which does
 *   not re-check slot/weight capacity in its SQLite tx), and only removes
 *   the ground item at line 955. Today single-threaded WorldState serializes
 *   all handlers, so concurrent pickups cannot interleave between 891 and 955;
 *   parallelizing handlers would require an atomic claim + re-check.
 *
 * Model scope and assumptions:
 * - Models Players = {"A", "B"} competing over one dropped item of count
 *   InitAmt (initially held by "A" before DropItem).
 * - Explicitly out of scope:
 *     * party loot distribution cursor (ground_items.rs:764-829, 957-959)
 *     * pet-collar metadata preservation (ground_items.rs:151-166, 923-934)
 *     * approach pathfinding geometry and AOI packet delivery order
 *     * Rust fixed integer widths / stack overflow vs mathematical integers
 * - Weak fairness holds on server settlement/cleanup steps (CommitPickup,
 *   RollbackPickup, ClearStaleApproach). DecayItem is intentionally left
 *   unfair so liveness does not depend on decay firing.
 *)
EXTENDS Integers

CONSTANTS
    InitAmt,
    AllowDecay,
    AllowFullBagA

Players == {"A", "B"}

VARIABLES
    connected,
    bagFull,
    itemState,
    owner,
    ownerCount,
    inv,
    groundAmt,
    decayedAmt,
    approaching,
    claiming,
    pickedAfterDecay,
    staleCleared,
    rolledBackFull,
    discWhileApproaching

playerVars == <<connected, bagFull, inv, approaching, claiming>>
worldVars == <<itemState, owner, ownerCount, groundAmt, decayedAmt>>
flagVars == <<pickedAfterDecay, staleCleared, rolledBackFull, discWhileApproaching>>
vars == <<playerVars, worldVars, flagVars>>

Init ==
    /\ connected = [p \in Players |-> TRUE]
    /\ bagFull = [p \in Players |-> IF p = "A" THEN AllowFullBagA ELSE FALSE]
    /\ itemState = "held"
    /\ owner = "A"
    /\ ownerCount = 0
    /\ inv = [p \in Players |-> IF p = "A" THEN InitAmt ELSE 0]
    /\ groundAmt = 0
    /\ decayedAmt = 0
    /\ approaching = [p \in Players |-> FALSE]
    /\ claiming = "none"
    /\ pickedAfterDecay = FALSE
    /\ staleCleared = FALSE
    /\ rolledBackFull = FALSE
    /\ discWhileApproaching = FALSE

(* DropItem: mirrors on_drop_item (ground_items.rs:401-532). *)
DropItem ==
    /\ itemState = "held"
    /\ owner = "A"
    /\ connected["A"]
    /\ claiming = "none"
    /\ inv["A"] = InitAmt
    /\ inv' = [inv EXCEPT !["A"] = 0]
    /\ groundAmt' = InitAmt
    /\ itemState' = "present"
    /\ owner' = "none"
    /\ UNCHANGED <<connected, bagFull, approaching, claiming, ownerCount, decayedAmt, flagVars>>

(* RequestPickup(p): mirrors on_pickup_request (ground_items.rs:534-644). *)
RequestPickup(p) ==
    /\ connected[p]
    /\ itemState = "present"
    /\ ~approaching[p]
    /\ claiming = "none"
    /\ approaching' = [approaching EXCEPT ![p] = TRUE]
    /\ UNCHANGED <<connected, bagFull, inv, claiming, worldVars, flagVars>>

(* BeginPickup(p): mirrors tick_ground_pickups arriving at ground item (647-708). *)
BeginPickup(p) ==
    /\ connected[p]
    /\ approaching[p]
    /\ claiming = "none"
    /\ claiming' = p
    /\ approaching' = [approaching EXCEPT ![p] = FALSE]
    /\ UNCHANGED <<connected, bagFull, inv, worldVars, flagVars>>

(* CommitPickup(p): mirrors execute_pickup_now success path (710-978). *)
CommitPickup(p) ==
    /\ claiming = p
    /\ connected[p]
    /\ itemState = "present"
    /\ groundAmt = InitAmt
    /\ ~bagFull[p]
    /\ inv' = [inv EXCEPT ![p] = @ + groundAmt]
    /\ groundAmt' = 0
    /\ itemState' = "picked"
    /\ owner' = p
    /\ ownerCount' = ownerCount + 1
    /\ pickedAfterDecay' = (pickedAfterDecay \/ itemState = "decayed")
    /\ claiming' = "none"
    /\ UNCHANGED <<connected, bagFull, approaching, decayedAmt, staleCleared, rolledBackFull, discWhileApproaching>>

(* RollbackPickup(p): mirrors execute_pickup_now refusal on full bag or vanished item. *)
RollbackPickup(p) ==
    /\ claiming = p
    /\ (itemState # "present" \/ bagFull[p])
    /\ staleCleared' = (staleCleared \/ itemState = "decayed")
    /\ rolledBackFull' = (rolledBackFull \/ (itemState = "present" /\ bagFull[p]))
    /\ claiming' = "none"
    /\ UNCHANGED <<connected, bagFull, inv, approaching, worldVars, pickedAfterDecay, discWhileApproaching>>

(* ClearStaleApproach(p): mirrors tick_ground_pickups cleanup when item vanished (677-687). *)
ClearStaleApproach(p) ==
    /\ approaching[p]
    /\ itemState # "present"
    /\ claiming = "none"
    /\ approaching' = [approaching EXCEPT ![p] = FALSE]
    /\ staleCleared' = (staleCleared \/ itemState = "decayed")
    /\ UNCHANGED <<connected, bagFull, inv, claiming, worldVars, pickedAfterDecay, rolledBackFull, discWhileApproaching>>

(* DecayItem: models GroundItemWorld eviction / canonical decay timer (150-175). *)
DecayItem ==
    /\ AllowDecay
    /\ itemState = "present"
    /\ claiming = "none"
    /\ groundAmt = InitAmt
    /\ decayedAmt' = decayedAmt + groundAmt
    /\ groundAmt' = 0
    /\ itemState' = "decayed"
    /\ UNCHANGED <<playerVars, owner, ownerCount, flagVars>>

(* Disconnect(p): mirrors despawn_session_actor (session.rs:162). *)
Disconnect(p) ==
    /\ connected[p]
    /\ claiming # p
    /\ connected' = [connected EXCEPT ![p] = FALSE]
    /\ discWhileApproaching' = (discWhileApproaching \/ approaching[p])
    /\ approaching' = [approaching EXCEPT ![p] = FALSE]
    /\ UNCHANGED <<bagFull, inv, claiming, worldVars, pickedAfterDecay, staleCleared, rolledBackFull>>

(* Done: terminal stuttering step once settled or both players disconnected. *)
Done ==
    /\ (itemState \in {"picked", "decayed"} \/ (~connected["A"] /\ ~connected["B"]))
    /\ claiming = "none"
    /\ ~approaching["A"]
    /\ ~approaching["B"]
    /\ UNCHANGED vars

Next ==
    \/ DropItem
    \/ \E p \in Players : RequestPickup(p)
    \/ \E p \in Players : BeginPickup(p)
    \/ \E p \in Players : CommitPickup(p)
    \/ \E p \in Players : RollbackPickup(p)
    \/ \E p \in Players : ClearStaleApproach(p)
    \/ DecayItem
    \/ \E p \in Players : Disconnect(p)
    \/ Done

Fairness ==
    /\ \A p \in Players : WF_vars(CommitPickup(p))
    /\ \A p \in Players : WF_vars(RollbackPickup(p))
    /\ \A p \in Players : WF_vars(ClearStaleApproach(p))

Spec == Init /\ [][Next]_vars /\ Fairness

(* ---- Invariants ---- *)

TypeOK ==
    /\ connected \in [Players -> BOOLEAN]
    /\ bagFull \in [Players -> BOOLEAN]
    /\ itemState \in {"held", "present", "picked", "decayed"}
    /\ owner \in {"none", "A", "B"}
    /\ ownerCount \in 0..2
    /\ inv \in [Players -> 0..(2 * InitAmt)]
    /\ groundAmt \in 0..InitAmt
    /\ decayedAmt \in 0..InitAmt
    /\ approaching \in [Players -> BOOLEAN]
    /\ claiming \in {"none", "A", "B"}
    /\ pickedAfterDecay \in BOOLEAN
    /\ staleCleared \in BOOLEAN
    /\ rolledBackFull \in BOOLEAN
    /\ discWhileApproaching \in BOOLEAN

AtMostOneOwner ==
    /\ ownerCount <= 1
    /\ (owner = "A" => inv["A"] = InitAmt /\ inv["B"] = 0)
    /\ (owner = "B" => inv["B"] = InitAmt /\ inv["A"] = 0)

Conservation ==
    inv["A"] + inv["B"] + groundAmt + decayedAmt = InitAmt

NoPickupAfterDecay ==
    /\ ~pickedAfterDecay
    /\ (itemState = "decayed" => owner = "none" /\ inv["A"] = 0 /\ inv["B"] = 0)

(* ---- Liveness ---- *)

EventuallyTerminates ==
    (claiming # "none" \/ (itemState # "present" /\ (approaching["A"] \/ approaching["B"])))
        ~> (claiming = "none" /\ (itemState = "present" \/ (~approaching["A"] /\ ~approaching["B"])))

(* ---- Reach witnesses ---- *)

ReachedPickedByB ==
    itemState = "picked" /\ owner = "B" /\ ownerCount = 1

ReachedFullBagRollback ==
    rolledBackFull /\ itemState = "picked" /\ owner = "B"

ReachedDecayAndStaleCleared ==
    itemState = "decayed" /\ staleCleared /\ decayedAmt = InitAmt

ReachedDisconnectWhileApproaching ==
    discWhileApproaching

=============================================================================
