//! Pure-safe player-to-player trade receiver capacity projection (C4 D2-5).
//!
//! Models the pre-cutover JS `BotTradeService.inventoryCapacity` admission
//! policy for one receiving character:
//!
//! * raw inventory rows (positive amount, including equipped rows) are counted;
//! * an already over-capacity receiver may give items away as long as the
//!   projected raw-row count does not exceed `max(slot_limit, current_rows)`;
//! * an already overweight receiver may give weight away as long as the
//!   projected load does not exceed `max(max_load, current_load)`; it cannot
//!   become heavier;
//! * a non-finite `max_load` (NaN or +/-Infinity) disables the weight guard,
//!   matching JS `!Number.isFinite(maxLoad)`;
//! * incoming stackable lines merge into the lowest-id remaining row matching
//!   `(selfId, enchant)` that is unequipped and carries no `petData` (the
//!   settlement delivery SQL target); a stack total above `max_stack` or a
//!   new row beyond the allowance is rejected.
//!
//! Rows with amount `<= 0` are ignored, matching the pre-cutover JS item
//! loader and the native bag query (both expose positive-amount rows only).
//!
//! Deliberate refinement over the JS projection, documented in
//! `verification/c4/gap-report.md` and `rule-registry.json`:
//!
//! * the JS projection keys stack targets and totals by `selfId` only and
//!   ignores equipped/petData rows; this helper follows the delivery SQL so the
//!   admission result equals the post-settlement row count;
//!
//! Failure priority is the JS `prepareCommit` order: slot capacity, then
//! weight, then stack overflow; [`combine_trade_capacity_failures`] applies
//! that order across both receivers of one settlement.

use std::collections::{BTreeMap, HashMap};

/// One positive-amount inventory row of the receiving character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TradeBagRow {
    pub id: i64,
    pub self_id: u32,
    pub amount: i64,
    pub enchant: i64,
    pub equipped: bool,
    pub pet_data: bool,
    pub mass: f64,
}

/// One outgoing offer line from the receiving character's own bag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TradeOutgoingLine {
    pub object_id: i64,
    pub amount: i64,
    pub mass: f64,
}

/// One incoming offer line the receiver is about to receive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TradeIncomingLine {
    pub self_id: u32,
    pub amount: i64,
    pub enchant: i64,
    pub stackable: bool,
    pub mass: f64,
}

/// Failure categories in the pre-cutover JS `prepareCommit` priority order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeCapacityFailure {
    Slots,
    Weight,
    Stack,
}

/// Projection of one receiver's inventory after releasing its own outgoing
/// offers and receiving the partner's incoming offers.
#[derive(Clone, Debug, PartialEq)]
pub struct TradeReceiverProjection {
    pub current_rows: usize,
    pub remaining_rows: usize,
    pub incoming_new_rows: usize,
    pub projected_rows: usize,
    pub slot_limit: usize,
    pub slots_ok: bool,
    pub current_load: f64,
    pub projected_load: f64,
    pub max_load: f64,
    pub weight_ok: bool,
    pub stack_ok: bool,
}

impl TradeReceiverProjection {
    /// First failure for this receiver in `slots -> weight -> stack` order.
    pub fn failure(&self) -> Option<TradeCapacityFailure> {
        if !self.slots_ok {
            Some(TradeCapacityFailure::Slots)
        } else if !self.weight_ok {
            Some(TradeCapacityFailure::Weight)
        } else if !self.stack_ok {
            Some(TradeCapacityFailure::Stack)
        } else {
            None
        }
    }

    /// True when the receiver admits the incoming offers.
    pub fn admitted(&self) -> bool {
        self.failure().is_none()
    }
}

/// Applies the JS settlement error priority across both receivers: either
/// receiver's capacity first, then either receiver's weight, then either
/// receiver's stack overflow.
pub fn combine_trade_capacity_failures(
    a: &TradeReceiverProjection,
    b: &TradeReceiverProjection,
) -> Option<TradeCapacityFailure> {
    if !a.slots_ok || !b.slots_ok {
        Some(TradeCapacityFailure::Slots)
    } else if !a.weight_ok || !b.weight_ok {
        Some(TradeCapacityFailure::Weight)
    } else if !a.stack_ok || !b.stack_ok {
        Some(TradeCapacityFailure::Stack)
    } else {
        None
    }
}

/// Projects one trade receiver's capacity after releasing its own outgoing
/// offers and adding the partner's incoming offers.
///
/// Inputs are expected to come from validated offers (`amount >= 1` and unique
/// outgoing object ids); `max_stack` is the C4 signed-32-bit stack cap. Returns
/// the raw-row slot projection, the f64 load projection and the per-category
/// admission flags without short-circuiting, so callers can apply the combined
/// error priority across both receivers.
///
/// Caller contract: incoming non-stackable lines always add fresh rows and are
/// not recorded in the stack merge-target map, so a later incoming stackable
/// line with the same `self_id` only merges into an existing delivery target
/// (or adds a new row). Per-line `stackable` disagreement for one `self_id` is
/// theoretical because the runtime and pre-cutover JS derive `stackable` from
/// the item template plus pet metadata, so all rows and lines for one item id
/// agree.
pub fn project_trade_receiver_capacity(
    bag: &[TradeBagRow],
    outgoing: &[TradeOutgoingLine],
    incoming: &[TradeIncomingLine],
    slot_limit: usize,
    max_load: f64,
    max_stack: u64,
) -> TradeReceiverProjection {
    // The pre-cutover JS item loader and native bag query expose only
    // positive-amount rows; keep the filter for parity with direct callers.
    let rows: Vec<&TradeBagRow> = bag.iter().filter(|row| row.amount > 0).collect();
    let current_rows = rows.len();

    let mut outgoing_qty: HashMap<i64, i64> = HashMap::with_capacity(outgoing.len());
    for line in outgoing {
        outgoing_qty.insert(line.object_id, line.amount);
    }

    // Match the JS summation order: full current load, then subtract outgoing
    // line loads and add incoming line loads.
    let current_load: f64 = rows.iter().map(|row| row.mass * (row.amount as f64)).sum();
    let outgoing_load: f64 = outgoing
        .iter()
        .map(|line| line.mass * (line.amount as f64))
        .sum();
    let incoming_load: f64 = incoming
        .iter()
        .map(|line| line.mass * (line.amount as f64))
        .sum();
    let projected_load = current_load - outgoing_load + incoming_load;

    // Delivery-target projection: settlement merges an incoming stackable line
    // into the lowest-id remaining row matching (selfId, enchant) that is
    // unequipped and has no petData; otherwise it inserts a new row.
    let mut remaining_rows = 0usize;
    let mut merge_targets: HashMap<(u32, i64), (i64, u64)> = HashMap::new();
    for row in &rows {
        let outgoing_count = outgoing_qty.get(&row.id).copied().unwrap_or(0);
        let remaining = row.amount.saturating_sub(outgoing_count);
        if remaining <= 0 {
            continue;
        }
        remaining_rows = remaining_rows.saturating_add(1);
        if row.equipped || row.pet_data {
            continue;
        }
        let key = (row.self_id, row.enchant);
        let amount = remaining as u64;
        match merge_targets.get_mut(&key) {
            Some((best_id, best_amount)) => {
                if row.id < *best_id {
                    *best_id = row.id;
                    *best_amount = amount;
                }
            }
            None => {
                merge_targets.insert(key, (row.id, amount));
            }
        }
    }

    let mut incoming_new_rows = 0usize;
    let mut stack_ok = true;
    for line in incoming {
        if line.amount <= 0 {
            stack_ok = false;
            continue;
        }
        if line.stackable {
            let key = (line.self_id, line.enchant);
            if let Some((_, amount)) = merge_targets.get_mut(&key) {
                let next = amount.saturating_add(line.amount as u64);
                if next > max_stack {
                    stack_ok = false;
                    *amount = max_stack;
                } else {
                    *amount = next;
                }
            } else {
                if line.amount as u64 > max_stack {
                    stack_ok = false;
                }
                incoming_new_rows = incoming_new_rows.saturating_add(1);
                merge_targets.insert(key, (i64::MIN, (line.amount as u64).min(max_stack)));
            }
        } else {
            incoming_new_rows = incoming_new_rows
                .saturating_add(usize::try_from(line.amount).unwrap_or(usize::MAX));
        }
    }

    let projected_rows = remaining_rows.saturating_add(incoming_new_rows);
    let slots_ok = projected_rows <= slot_limit.max(current_rows);
    let weight_ok = !max_load.is_finite() || projected_load <= max_load.max(current_load);

    TradeReceiverProjection {
        current_rows,
        remaining_rows,
        incoming_new_rows,
        projected_rows,
        slot_limit,
        slots_ok,
        current_load,
        projected_load,
        max_load,
        weight_ok,
        stack_ok,
    }
}

/// Phase of the C4 player-to-player trade escrow state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeEscrowPhase {
    Idle,
    Requested,
    Open,
    Settled,
    Cancelled,
}

impl TradeEscrowPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Requested => "requested",
            Self::Open => "open",
            Self::Settled => "settled",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "idle" => Some(Self::Idle),
            "requested" => Some(Self::Requested),
            "open" => Some(Self::Open),
            "settled" => Some(Self::Settled),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

/// Snapshot of the C4 trade escrow state (`trade.escrow_lifecycle`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TradeEscrowState {
    pub phase: TradeEscrowPhase,
    pub a_confirmed: bool,
    pub b_confirmed: bool,
}

/// Applies one transition event to the trade escrow state machine.
/// Returns `(next_state, changed)`.
pub fn step_trade_escrow(state: TradeEscrowState, action: &str) -> Option<(TradeEscrowState, bool)> {
    let unchanged = Some((state, false));
    let cancelled = TradeEscrowState {
        phase: TradeEscrowPhase::Cancelled,
        a_confirmed: false,
        b_confirmed: false,
    };
    match state.phase {
        TradeEscrowPhase::Idle => match action {
            "request" => Some((
                TradeEscrowState {
                    phase: TradeEscrowPhase::Requested,
                    a_confirmed: false,
                    b_confirmed: false,
                },
                true,
            )),
            "accept" | "decline" | "expire" | "confirmA" | "confirmB" | "cancel"
            | "partnerGone" | "partnerDead" | "partnerStore" | "outOfRange" | "add" => unchanged,
            _ => None,
        },
        TradeEscrowPhase::Requested => match action {
            "accept" => Some((
                TradeEscrowState {
                    phase: TradeEscrowPhase::Open,
                    a_confirmed: false,
                    b_confirmed: false,
                },
                true,
            )),
            "decline" | "expire" | "cancel" | "partnerGone" | "partnerDead"
            | "partnerStore" | "outOfRange" => Some((cancelled, true)),
            "request" | "confirmA" | "confirmB" | "add" => unchanged,
            _ => None,
        },
        TradeEscrowPhase::Open => match action {
            "confirmA" => {
                if state.a_confirmed {
                    if state.b_confirmed {
                        Some((
                            TradeEscrowState {
                                phase: TradeEscrowPhase::Settled,
                                a_confirmed: true,
                                b_confirmed: true,
                            },
                            true,
                        ))
                    } else {
                        unchanged
                    }
                } else {
                    let next_phase = if state.b_confirmed {
                        TradeEscrowPhase::Settled
                    } else {
                        TradeEscrowPhase::Open
                    };
                    Some((
                        TradeEscrowState {
                            phase: next_phase,
                            a_confirmed: true,
                            b_confirmed: state.b_confirmed,
                        },
                        true,
                    ))
                }
            }
            "confirmB" => {
                if state.b_confirmed {
                    if state.a_confirmed {
                        Some((
                            TradeEscrowState {
                                phase: TradeEscrowPhase::Settled,
                                a_confirmed: true,
                                b_confirmed: true,
                            },
                            true,
                        ))
                    } else {
                        unchanged
                    }
                } else {
                    let next_phase = if state.a_confirmed {
                        TradeEscrowPhase::Settled
                    } else {
                        TradeEscrowPhase::Open
                    };
                    Some((
                        TradeEscrowState {
                            phase: next_phase,
                            a_confirmed: state.a_confirmed,
                            b_confirmed: true,
                        },
                        true,
                    ))
                }
            }
            "cancel" | "partnerGone" | "partnerDead" | "partnerStore" | "outOfRange" => {
                Some((cancelled, true))
            }
            "add" => {
                if state.a_confirmed || state.b_confirmed {
                    unchanged
                } else {
                    Some((state, true))
                }
            }
            "request" | "accept" | "decline" | "expire" => unchanged,
            _ => None,
        },
        TradeEscrowPhase::Settled | TradeEscrowPhase::Cancelled => match action {
            "request" | "accept" | "decline" | "expire" | "confirmA" | "confirmB" | "cancel"
            | "partnerGone" | "partnerDead" | "partnerStore" | "outOfRange" | "add" => unchanged,
            _ => None,
        },
    }
}

/// Outcome of `settle_player_trade_pure` (`trade.settlement_conservation`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeSettlementOutcome {
    pub allowed: bool,
    pub reason: Option<&'static str>,
    pub a_after: BTreeMap<(u32, i32), i64>,
    pub b_after: BTreeMap<(u32, i32), i64>,
    pub total_before: BTreeMap<(u32, i32), i64>,
    pub total_after: BTreeMap<(u32, i32), i64>,
    pub conserved: bool,
    pub adena_conserved: bool,
}

fn agg_trade_map_checked(items: &[(u32, i32, i64)]) -> Result<BTreeMap<(u32, i32), i64>, &'static str> {
    let mut map = BTreeMap::new();
    for &(self_id, enchant, amount) in items {
        if amount < 0 {
            return Err("invalid-amount");
        }
        if amount == 0 {
            continue;
        }
        let e = map.entry((self_id, enchant)).or_insert(0i64);
        *e = e.checked_add(amount).ok_or("stack-overflow")?;
    }
    Ok(map)
}

fn combine_maps_checked(
    a: &BTreeMap<(u32, i32), i64>,
    b: &BTreeMap<(u32, i32), i64>,
) -> Result<BTreeMap<(u32, i32), i64>, &'static str> {
    let mut out = a.clone();
    for (&k, &v) in b {
        let e = out.entry(k).or_insert(0i64);
        *e = e.checked_add(v).ok_or("stack-overflow")?;
    }
    Ok(out)
}

/// Pure conservation-checked player-to-player trade swap (`trade.settlement_conservation`).
pub fn settle_player_trade_pure(
    a_items: &[(u32, i32, i64)],
    b_items: &[(u32, i32, i64)],
    a_offer: &[(u32, i32, i64)],
    b_offer: &[(u32, i32, i64)],
) -> TradeSettlementOutcome {
    let reject = |reason: &'static str| TradeSettlementOutcome {
        allowed: false,
        reason: Some(reason),
        a_after: BTreeMap::new(),
        b_after: BTreeMap::new(),
        total_before: BTreeMap::new(),
        total_after: BTreeMap::new(),
        conserved: false,
        adena_conserved: false,
    };
    let mut a_map = match agg_trade_map_checked(a_items) {
        Ok(m) => m,
        Err(r) => return reject(r),
    };
    let mut b_map = match agg_trade_map_checked(b_items) {
        Ok(m) => m,
        Err(r) => return reject(r),
    };
    let total_before = match combine_maps_checked(&a_map, &b_map) {
        Ok(m) => m,
        Err(r) => return reject(r),
    };

    let a_out = match agg_trade_map_checked(a_offer) {
        Ok(m) => m,
        Err(r) => return reject(r),
    };
    let b_out = match agg_trade_map_checked(b_offer) {
        Ok(m) => m,
        Err(r) => return reject(r),
    };

    for (&k, &amt) in &a_out {
        if a_map.get(&k).copied().unwrap_or(0) < amt {
            return reject("offer-not-owned");
        }
    }
    for (&k, &amt) in &b_out {
        if b_map.get(&k).copied().unwrap_or(0) < amt {
            return reject("offer-not-owned");
        }
    }

    for (&k, &amt) in &a_out {
        let rem = a_map[&k] - amt;
        if rem == 0 {
            a_map.remove(&k);
        } else {
            a_map.insert(k, rem);
        }
    }
    for (&k, &amt) in &b_out {
        let rem = b_map[&k] - amt;
        if rem == 0 {
            b_map.remove(&k);
        } else {
            b_map.insert(k, rem);
        }
    }

    for (&k, &amt) in &b_out {
        let cur = a_map.get(&k).copied().unwrap_or(0);
        let Some(next) = cur.checked_add(amt) else {
            return reject("stack-overflow");
        };
        if next > i64::from(i32::MAX) {
            return reject("stack-overflow");
        }
        a_map.insert(k, next);
    }
    for (&k, &amt) in &a_out {
        let cur = b_map.get(&k).copied().unwrap_or(0);
        let Some(next) = cur.checked_add(amt) else {
            return reject("stack-overflow");
        };
        if next > i64::from(i32::MAX) {
            return reject("stack-overflow");
        }
        b_map.insert(k, next);
    }

    let total_after = match combine_maps_checked(&a_map, &b_map) {
        Ok(m) => m,
        Err(r) => return reject(r),
    };
    let conserved = total_before == total_after;
    let adena_conserved =
        total_before.get(&(57, 0)).copied().unwrap_or(0) == total_after.get(&(57, 0)).copied().unwrap_or(0);

    TradeSettlementOutcome {
        allowed: true,
        reason: None,
        a_after: a_map,
        b_after: b_map,
        total_before,
        total_after,
        conserved,
        adena_conserved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX_STACK: u64 = 2_147_483_647;

    fn row(id: i64, self_id: u32, amount: i64, mass: f64) -> TradeBagRow {
        TradeBagRow {
            id,
            self_id,
            amount,
            enchant: 0,
            equipped: false,
            pet_data: false,
            mass,
        }
    }

    fn out(object_id: i64, amount: i64, mass: f64) -> TradeOutgoingLine {
        TradeOutgoingLine {
            object_id,
            amount,
            mass,
        }
    }

    fn inc(self_id: u32, amount: i64, stackable: bool, mass: f64) -> TradeIncomingLine {
        TradeIncomingLine {
            self_id,
            amount,
            enchant: 0,
            stackable,
            mass,
        }
    }

    fn filled_rows(count: usize) -> Vec<TradeBagRow> {
        (0..count)
            .map(|i| row(1000 + i as i64, 1000 + i as u32, 1, 1.0))
            .collect()
    }

    #[test]
    fn over_capacity_receiver_may_give_items_away_but_not_add_rows() {
        let mut bag = filled_rows(82);
        bag.push(row(5000, 471, 1, 1.0));
        // Giving away the 83rd row: 82 remaining <= max(80, 83).
        let give_away = project_trade_receiver_capacity(
            &bag,
            &[out(5000, 1, 1.0)],
            &[],
            80,
            100_000.0,
            MAX_STACK,
        );
        assert!(give_away.slots_ok);
        assert_eq!(give_away.projected_rows, 82);
        assert!(give_away.admitted());

        // Giving one row but receiving two new rows would grow to 84 > 83.
        let grow = project_trade_receiver_capacity(
            &bag,
            &[out(5000, 1, 1.0)],
            &[inc(900, 1, false, 1.0), inc(901, 1, false, 1.0)],
            80,
            100_000.0,
            MAX_STACK,
        );
        assert_eq!(grow.remaining_rows, 82);
        assert_eq!(grow.incoming_new_rows, 2);
        assert_eq!(grow.projected_rows, 84);
        assert_eq!(grow.failure(), Some(TradeCapacityFailure::Slots));
    }

    #[test]
    fn outgoing_freed_slot_and_partial_stack_rules() {
        let mut bag = filled_rows(80);
        // A fully consumed row frees one slot, so an incoming new row fits at 80/80.
        let freed = project_trade_receiver_capacity(
            &bag,
            &[out(1000, 1, 1.0)],
            &[inc(9000, 1, true, 1.0)],
            80,
            100_000.0,
            MAX_STACK,
        );
        assert_eq!(freed.remaining_rows, 79);
        assert_eq!(freed.incoming_new_rows, 1);
        assert!(freed.slots_ok);

        // Taking only one unit from a two-unit row keeps the row: no freed slot.
        bag[0].amount = 2;
        let partial = project_trade_receiver_capacity(
            &bag,
            &[out(1000, 1, 1.0)],
            &[inc(9000, 1, true, 1.0)],
            80,
            100_000.0,
            MAX_STACK,
        );
        assert_eq!(partial.remaining_rows, 80);
        assert_eq!(partial.projected_rows, 81);
        assert_eq!(partial.failure(), Some(TradeCapacityFailure::Slots));
    }

    #[test]
    fn overweight_receiver_may_unload_and_swap_but_not_get_heavier() {
        let bag = vec![row(1, 57, 200, 1.0)];
        // 200 current load, 100 max: give 20 away -> 180 <= max(100, 200).
        let unload =
            project_trade_receiver_capacity(&bag, &[out(1, 20, 1.0)], &[], 80, 100.0, MAX_STACK);
        assert_eq!(unload.current_load, 200.0);
        assert_eq!(unload.projected_load, 180.0);
        assert!(unload.weight_ok);

        // Equal-weight swap keeps the 200 load, still <= max(100, 200).
        let swap = project_trade_receiver_capacity(
            &bag,
            &[out(1, 20, 1.0)],
            &[inc(2, 20, true, 1.0)],
            80,
            100.0,
            MAX_STACK,
        );
        assert_eq!(swap.projected_load, 200.0);
        assert!(swap.weight_ok);

        // Receiving 20 more while already overloaded would reach 220 > 200.
        let heavier = project_trade_receiver_capacity(
            &bag,
            &[],
            &[inc(2, 20, true, 1.0)],
            80,
            100.0,
            MAX_STACK,
        );
        assert_eq!(heavier.projected_load, 220.0);
        assert_eq!(heavier.failure(), Some(TradeCapacityFailure::Weight));
    }

    #[test]
    fn weight_guard_matches_js_non_finite_and_zero_max_load_edges() {
        let bag = vec![row(1, 57, 10, 1.0)];
        let heavy = [inc(2, 20, true, 1.0)];
        for max_load in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let p = project_trade_receiver_capacity(&bag, &[], &heavy, 80, max_load, MAX_STACK);
            assert!(
                p.weight_ok,
                "non-finite max_load {max_load} disables the guard"
            );
        }
        // Finite zero is a real zero allowance in JS: a 10-load bag receiving
        // 20 more exceeds max(0, 10).
        let zero = project_trade_receiver_capacity(&bag, &[], &heavy, 80, 0.0, MAX_STACK);
        assert!(!zero.weight_ok);
        // But an overweight bag (10 > 0) may still unload down to 10.
        let zero_unload =
            project_trade_receiver_capacity(&bag, &[out(1, 5, 1.0)], &[], 80, 0.0, MAX_STACK);
        assert!(zero_unload.weight_ok);
        assert_eq!(zero_unload.projected_load, 5.0);
    }

    #[test]
    fn duplicate_stack_rows_merge_into_lowest_id_and_overflow_on_that_row() {
        // The lower-id row has room; a later row near MAX_STACK must not cause
        // a false overflow nor absorb the merge.
        let bag = vec![row(10, 57, 10, 0.0), row(20, 57, MAX_STACK as i64 - 5, 0.0)];
        let ok = project_trade_receiver_capacity(
            &bag,
            &[],
            &[inc(57, 100, true, 0.0)],
            80,
            100.0,
            MAX_STACK,
        );
        assert!(ok.stack_ok);
        assert_eq!(ok.incoming_new_rows, 0);
        assert_eq!(ok.projected_rows, 2);

        // When the lowest-id row itself lacks headroom, the merge overflows.
        let bag = vec![row(20, 57, MAX_STACK as i64 - 5, 0.0), row(50, 57, 10, 0.0)];
        let overflow = project_trade_receiver_capacity(
            &bag,
            &[],
            &[inc(57, 100, true, 0.0)],
            80,
            100.0,
            MAX_STACK,
        );
        assert!(!overflow.stack_ok);
        assert_eq!(overflow.failure(), Some(TradeCapacityFailure::Stack));
    }

    #[test]
    fn enchanted_stacks_key_by_self_id_and_enchant_and_skip_equipped_or_pet_rows() {
        // Full bag with an enchant-0 potion row; an enchant-1 incoming stack
        // needs its own delivery row (JS keys by selfId only and would admit).
        let mut bag = filled_rows(79);
        bag.push(row(90, 2000, 1, 0.0));
        let mut enchanted = inc(2000, 1, true, 0.0);
        enchanted.enchant = 1;
        let mismatch =
            project_trade_receiver_capacity(&bag, &[], &[enchanted], 80, 100_000.0, MAX_STACK);
        assert_eq!(mismatch.remaining_rows, 80);
        assert_eq!(mismatch.incoming_new_rows, 1);
        assert_eq!(mismatch.failure(), Some(TradeCapacityFailure::Slots));

        // With a matching enchant-1 target the incoming line merges and fits.
        let mut bag = filled_rows(79);
        let mut target = row(90, 2000, 1, 0.0);
        target.enchant = 1;
        bag.push(target);
        let merged =
            project_trade_receiver_capacity(&bag, &[], &[enchanted], 80, 100_000.0, MAX_STACK);
        assert_eq!(merged.incoming_new_rows, 0);
        assert!(merged.admitted());

        // An equipped or petData row is not a delivery merge target.
        let mut bag = filled_rows(79);
        let mut equipped = row(90, 2000, 1, 0.0);
        equipped.equipped = true;
        bag.push(equipped);
        let no_target = project_trade_receiver_capacity(
            &bag,
            &[],
            &[inc(2000, 1, true, 0.0)],
            80,
            100_000.0,
            MAX_STACK,
        );
        assert_eq!(no_target.incoming_new_rows, 1);
        assert_eq!(no_target.failure(), Some(TradeCapacityFailure::Slots));

        let mut bag = filled_rows(79);
        let mut pet = row(90, 2000, 1, 0.0);
        pet.pet_data = true;
        bag.push(pet);
        let no_target = project_trade_receiver_capacity(
            &bag,
            &[],
            &[inc(2000, 1, true, 0.0)],
            80,
            100_000.0,
            MAX_STACK,
        );
        assert_eq!(no_target.incoming_new_rows, 1);
        assert_eq!(no_target.failure(), Some(TradeCapacityFailure::Slots));
    }

    #[test]
    fn combined_failure_priority_is_slots_then_weight_then_stack() {
        let ok = project_trade_receiver_capacity(&filled_rows(1), &[], &[], 80, 100.0, MAX_STACK);
        let slots = project_trade_receiver_capacity(
            &filled_rows(80),
            &[],
            &[inc(9000, 1, true, 1.0)],
            80,
            100.0,
            MAX_STACK,
        );
        let weight = project_trade_receiver_capacity(
            &filled_rows(1),
            &[],
            &[inc(9000, 200, true, 1.0)],
            80,
            100.0,
            MAX_STACK,
        );
        let stack = project_trade_receiver_capacity(
            &[row(1, 57, MAX_STACK as i64 - 1, 0.0)],
            &[],
            &[inc(57, 10, true, 0.0)],
            80,
            100_000.0,
            MAX_STACK,
        );
        assert_eq!(
            combined_failure(&ok, &weight),
            Some(TradeCapacityFailure::Weight)
        );
        assert_eq!(
            combined_failure(&weight, &ok),
            Some(TradeCapacityFailure::Weight)
        );
        assert_eq!(
            combined_failure(&weight, &slots),
            Some(TradeCapacityFailure::Slots)
        );
        assert_eq!(
            combined_failure(&slots, &weight),
            Some(TradeCapacityFailure::Slots)
        );
        assert_eq!(
            combined_failure(&stack, &weight),
            Some(TradeCapacityFailure::Weight)
        );
        assert_eq!(
            combined_failure(&weight, &stack),
            Some(TradeCapacityFailure::Weight)
        );
        assert_eq!(
            combined_failure(&stack, &slots),
            Some(TradeCapacityFailure::Slots)
        );
        assert_eq!(
            combined_failure(&stack, &ok),
            Some(TradeCapacityFailure::Stack)
        );
        assert_eq!(combined_failure(&ok, &ok), None);
    }

    #[test]
    fn escrow_and_settlement_reject_negative_and_overflow() {
        assert_eq!(
            step_trade_escrow(
                TradeEscrowState {
                    phase: TradeEscrowPhase::Open,
                    a_confirmed: true,
                    b_confirmed: true,
                },
                "confirmA"
            ),
            Some((
                TradeEscrowState {
                    phase: TradeEscrowPhase::Settled,
                    a_confirmed: true,
                    b_confirmed: true,
                },
                true
            ))
        );
        assert_eq!(
            settle_player_trade_pure(&[(51, 0, 1)], &[], &[(51, 0, -5)], &[]).reason,
            Some("invalid-amount")
        );
        assert_eq!(
            settle_player_trade_pure(&[(51, 0, i64::MAX - 10)], &[(51, 0, 100)], &[], &[]).reason,
            Some("stack-overflow")
        );
    }

    fn combined_failure(
        a: &TradeReceiverProjection,
        b: &TradeReceiverProjection,
    ) -> Option<TradeCapacityFailure> {
        combine_trade_capacity_failures(a, b)
    }
}
