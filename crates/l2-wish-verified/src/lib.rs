#![forbid(unsafe_code)]
//! Pure safe integer Rust kernel for L2Solo's `WishNetwork.js` discrete invariants.
//! Written in the Aeneas-supported Rust subset so Charon + Aeneas translate this exact
//! production crate directly to Lean 4 (`crates/l2-wish-lean`) with zero model drift.

pub const MAX_DEPTH: usize = 6;
pub const MAX_BRANCHES: u64 = 8;

/// Result of `WishNetwork.remainingQuantity` plus exact stock consumption breakdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemainingQuantity {
    pub to_order: u64,
    pub to_execute: u64,
    pub used_physical: u64,
    pub used_incoming: u64,
}

/// Exact integer version of `WishNetwork.remainingQuantity({ required, freePhysical, acceptedIncoming })`.
pub fn remaining_quantity(
    required: u64,
    free_physical: u64,
    accepted_incoming: u64,
) -> RemainingQuantity {
    let used_physical = if required < free_physical {
        required
    } else {
        free_physical
    };
    let to_execute = required - used_physical;
    let used_incoming = if to_execute < accepted_incoming {
        to_execute
    } else {
        accepted_incoming
    };
    let to_order = to_execute - used_incoming;
    RemainingQuantity {
        to_order,
        to_execute,
        used_physical,
        used_incoming,
    }
}

/// Exact integer version of `WishNetwork.cashCharge(price, reserved)`.
pub fn cash_charge(price: u64, reserved: u64) -> u64 {
    if price > reserved {
        price - reserved
    } else {
        0
    }
}

/// Computes `ceil(amount / divisor)` safely for craft/crystallize batches and native command draws.
/// Mirrors `Math.ceil(amount / (divisor >= 1 ? divisor : 1))`.
pub fn ceil_batches(amount: u64, divisor: u64) -> u64 {
    if divisor <= 1 {
        return amount;
    }
    let q = amount / divisor;
    let r = amount % divisor;
    if r > 0 {
        q + 1
    } else {
        q
    }
}

/// Native command draws for `batches` given `per_command` (`WishNetwork.commands`).
pub fn command_draws(batches: u64, per_command: u64) -> u64 {
    ceil_batches(batches, per_command)
}

/// Exact integer version of `WishNetwork.mergedBranches(kinds, batches)`.
/// Computes `C(kinds + batches - 1, batches)`, stopping as soon as it exceeds `MAX_BRANCHES`.
pub fn merged_branches(kinds: u64, batches: u64) -> u64 {
    if kinds <= 1 || batches == 0 {
        return 1;
    }
    let mut total: u64 = 1;
    let mut at: u64 = 1;
    while at <= batches && total <= MAX_BRANCHES {
        let factor = match (kinds - 1).checked_add(at) {
            Some(v) => v,
            None => return MAX_BRANCHES + 1,
        };
        let prod = match total.checked_mul(factor) {
            Some(v) => v,
            None => return MAX_BRANCHES + 1,
        };
        total = prod / at;
        at += 1;
    }
    total
}

/// Result of allocating stock for a single item node during `WishNetwork.solve`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StockAllocationStep {
    pub owned_claimed: u64,
    pub incoming_claimed: u64,
    pub to_order: u64,
    pub awaiting_incoming: bool,
    pub fully_covered: bool,
}

/// Exact equivalent of `WishNetwork.js:356-374`:
/// subtracts prior claims from `(stock_owned, stock_incoming)` and returns `(step, new_used)`.
pub fn allocate_item_stock(
    stock_owned: u64,
    stock_incoming: u64,
    prior_used: u64,
    requested: u64,
) -> (StockAllocationStep, u64) {
    let free_physical = if stock_owned > prior_used {
        stock_owned - prior_used
    } else {
        0
    };
    let used_from_incoming = if prior_used > stock_owned {
        prior_used - stock_owned
    } else {
        0
    };
    let free_incoming = if stock_incoming > used_from_incoming {
        stock_incoming - used_from_incoming
    } else {
        0
    };
    let rem = remaining_quantity(requested, free_physical, free_incoming);
    let claimed = rem.used_physical + rem.used_incoming;
    let new_used = prior_used + claimed;
    let step = StockAllocationStep {
        owned_claimed: rem.used_physical,
        incoming_claimed: rem.used_incoming,
        to_order: rem.to_order,
        awaiting_incoming: rem.used_incoming > 0,
        fully_covered: rem.to_order == 0,
    };
    (step, new_used)
}

/// Merges a child branch's stock claim into the alternative-path upper bound (`WishNetwork.js:488`):
/// `alternativeUse[i] = max(alternativeUse[i], localUsed[i])`.
pub fn merge_used_bound(alt_used: u64, local_used: u64) -> u64 {
    if local_used > alt_used {
        local_used
    } else {
        alt_used
    }
}

/// Expected cost scaling for `untilSuccess` probabilistic crafts (`WishNetwork.js:467-471`):
/// `prob_bps` is success probability in basis points (`1..=10_000`).
pub fn scale_until_success(cost: u64, prob_bps: u64) -> u64 {
    if prob_bps == 0 || prob_bps >= 10_000 {
        return cost;
    }
    (cost * 10_000) / prob_bps
}

/// Discrete key used to prove strict weak ordering of ordinary-mode plan comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanRankKey {
    pub executable: bool,
    pub supported: bool,
    pub effort: u64,
    pub price: u64,
}

/// Strict weak ordering comparator for ordinary mode (`executable desc, supported desc, effort asc, price asc`).
pub fn is_better_rank(cand: &PlanRankKey, best: &PlanRankKey) -> bool {
    if cand.executable != best.executable {
        return cand.executable;
    }
    if cand.supported != best.supported {
        return cand.supported;
    }
    if cand.effort != best.effort {
        return cand.effort < best.effort;
    }
    cand.price < best.price
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_remaining_quantity_conservation() {
        for req in 0..=10 {
            for phys in 0..=10 {
                for inc in 0..=10 {
                    let r = remaining_quantity(req, phys, inc);
                    assert!(r.used_physical <= phys);
                    assert!(r.used_incoming <= inc);
                    assert_eq!(r.used_physical + r.used_incoming + r.to_order, req);
                    assert_eq!(r.to_execute, r.used_incoming + r.to_order);
                }
            }
        }
    }

    #[test]
    fn test_allocate_item_stock_no_double_spend() {
        for owned in 0..=6 {
            for inc in 0..=6 {
                for prior in 0..=(owned + inc) {
                    for req in 0..=8 {
                        let (step, new_used) = allocate_item_stock(owned, inc, prior, req);
                        assert!(new_used >= prior);
                        assert!(new_used <= owned + inc);
                        assert_eq!(step.owned_claimed + step.incoming_claimed + step.to_order, req);
                        assert_eq!(new_used, prior + step.owned_claimed + step.incoming_claimed);
                    }
                }
            }
        }
    }

    #[test]
    fn test_merged_branches_values() {
        assert_eq!(merged_branches(1, 5), 1);
        assert_eq!(merged_branches(2, 0), 1);
        assert_eq!(merged_branches(2, 1), 2);
        assert_eq!(merged_branches(2, 7), 8);
        assert_eq!(merged_branches(2, 8), 9);
        assert_eq!(merged_branches(3, 3), 10);
    }
}
