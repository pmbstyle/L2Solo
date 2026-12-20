#![forbid(unsafe_code)]

//! Pure-safe C4 Clan Hall auction, deposit, rent, and repossession rules
//! (`clan_hall.auction_and_rent`).

pub const CLAN_HALL_MIN_LEVEL: i64 = 2;
pub const CLAN_HALL_AUCTION_CANCEL_FEE_PCT: i64 = 10;
pub const CLAN_HALL_DAY_SEC: i64 = 86_400;
pub const CLAN_HALL_AUTO_SELL_DAY: i64 = 7;
pub const CLAN_HALL_AUTO_SELL_TAX_PCT: i64 = 10;
pub const CLAN_HALL_RENT_FAIL_LIMIT: i64 = 8;
pub const CLAN_HALL_LOCKOUT_SEC: i64 = 604_800;

/// Inputs for checking whether a clan may place an auction bid.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClanHallBidInput {
    pub level: i64,
    pub has_clan: bool,
    pub is_leader: bool,
    pub dissolving: bool,
    pub already_owns: bool,
    pub auction_open: bool,
    pub amount: i64,
    pub minimum: i64,
    pub previous: i64,
}

/// Evaluates whether a clan hall bid is accepted.
#[inline]
pub fn clan_hall_bid_allowed(input: &ClanHallBidInput) -> bool {
    input.has_clan
        && input.is_leader
        && input.level >= CLAN_HALL_MIN_LEVEL
        && !input.dissolving
        && !input.already_owns
        && input.auction_open
        && input.amount > 0
        && input.minimum >= 0
        && input.previous >= 0
        && input.amount >= input.minimum
        && input.amount > input.previous
}

/// Computes `(refund, fee)` when cancelling an auction bid (10% fee rounded up).
#[inline]
pub fn clan_hall_cancel_refund(amount: i64) -> (i64, i64) {
    if amount <= 0 {
        return (0, 0);
    }
    let keep_pct = (100 - CLAN_HALL_AUCTION_CANCEL_FEE_PCT) as i128;
    let refund = ((amount as i128) * keep_pct / 100) as i64;
    let fee = amount.saturating_sub(refund);
    (refund, fee)
}

/// One auction bid entry for deterministic winner selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanHallBid {
    pub clan_id: i64,
    pub amount: i64,
    pub placed_at: i64,
}

/// Selects the auction winner: highest `amount`, then earliest `placed_at`, then lowest `clan_id`.
/// Returns `(winner_clan_id, winner_amount, no_sale)`.
pub fn settle_clan_hall_auction(bids: &[ClanHallBid]) -> (Option<i64>, Option<i64>, bool) {
    let best = bids.iter().min_by(|a, b| {
        b.amount
            .cmp(&a.amount)
            .then_with(|| a.placed_at.cmp(&b.placed_at))
            .then_with(|| a.clan_id.cmp(&b.clan_id))
    });
    match best {
        Some(w) => (Some(w.clan_id), Some(w.amount), false),
        None => (None, None, true),
    }
}

/// Computes auction end timestamp (`now + max(n_day, 0) * 86_400`).
#[inline]
pub fn clan_hall_auction_end(now: i64, n_day: i64) -> i64 {
    now.saturating_add(n_day.max(0).saturating_mul(CLAN_HALL_DAY_SEC))
}

/// Evaluates listing-deposit disposition (`"returned"` iff sold and not cancelled).
#[inline]
pub fn clan_hall_deposit_outcome(sold: bool, cancelled: bool) -> &'static str {
    if sold && !cancelled {
        "returned"
    } else {
        "forfeited"
    }
}

/// Evaluates rent-failure counter: returns `(next_cost_active, auto_sale)`.
#[inline]
pub fn clan_hall_rent_fail_outcome(cost_fail: i64) -> (bool, bool) {
    let auto_sale = cost_fail >= CLAN_HALL_RENT_FAIL_LIMIT;
    (!auto_sale, auto_sale)
}

/// Evaluates whether unowned hall auto-sale triggers (`C4Spec/Siege.lean`).
#[inline]
pub fn clan_hall_auto_sale_triggered(
    owner: i64,
    state: i64,
    auto_sell_flag: bool,
    auto_sell_at: i64,
    now: i64,
) -> bool {
    owner == 0 && (state == 1 || (auto_sell_flag && state == 4 && now >= auto_sell_at))
}

/// Evaluates whether the 7-day post-cancel listing lockout is still active.
#[inline]
pub fn clan_hall_sale_cancel_locked(last_cancel: i64, now: i64) -> bool {
    now < last_cancel.saturating_add(CLAN_HALL_LOCKOUT_SEC)
}

/// Evaluates periodic rent settlement: `(payable, repossessed, owner_cleared, round_bump)`.
#[inline]
pub fn evaluate_clan_hall_rent(
    spendable: i64,
    weekly_rent: i64,
    periods: i64,
    rent_due_at: i64,
    now: i64,
    week: i64,
) -> (bool, bool, bool, i64) {
    let due = (weekly_rent.max(0) as i128) * (periods.max(0) as i128);
    if spendable >= 0 && (spendable as i128) >= due {
        return (true, false, false, 0);
    }
    if now >= rent_due_at.saturating_add(week.max(0)) {
        (false, true, true, 1)
    } else {
        (false, false, false, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clan_hall_bid_refund_settle_and_rent_match_c4() {
        let base = ClanHallBidInput {
            level: 3,
            has_clan: true,
            is_leader: true,
            auction_open: true,
            amount: 20_000_000,
            minimum: 20_000_000,
            previous: 0,
            ..Default::default()
        };
        assert!(clan_hall_bid_allowed(&base));
        assert!(!clan_hall_bid_allowed(&ClanHallBidInput { level: 1, ..base }));
        assert!(!clan_hall_bid_allowed(&ClanHallBidInput { is_leader: false, ..base }));
        assert!(!clan_hall_bid_allowed(&ClanHallBidInput {
            previous: 20_000_000,
            ..base
        }));
        assert!(clan_hall_bid_allowed(&ClanHallBidInput {
            amount: 20_000_001,
            previous: 20_000_000,
            ..base
        }));

        assert_eq!(clan_hall_cancel_refund(0), (0, 0));
        assert_eq!(clan_hall_cancel_refund(10), (9, 1));
        assert_eq!(clan_hall_cancel_refund(99), (89, 10));
        assert_eq!(clan_hall_cancel_refund(123_456_789), (111_111_110, 12_345_679));
        let (big_ref, big_fee) = clan_hall_cancel_refund(i64::MAX);
        assert!(big_ref > big_fee);
        assert_eq!(big_ref + big_fee, i64::MAX);

        assert!(!clan_hall_bid_allowed(&ClanHallBidInput {
            amount: 0,
            minimum: -1,
            previous: -2,
            ..base
        }));

        assert_eq!(settle_clan_hall_auction(&[]), (None, None, true));
        assert_eq!(
            settle_clan_hall_auction(&[
                ClanHallBid { clan_id: 6, amount: 30_000_000, placed_at: 10 },
                ClanHallBid { clan_id: 5, amount: 30_000_000, placed_at: 5 },
            ]),
            (Some(5), Some(30_000_000), false)
        );
        assert_eq!(
            settle_clan_hall_auction(&[
                ClanHallBid { clan_id: 7, amount: 30_000_000, placed_at: 5 },
                ClanHallBid { clan_id: 5, amount: 30_000_000, placed_at: 5 },
            ]),
            (Some(5), Some(30_000_000), false)
        );

        assert_eq!(clan_hall_deposit_outcome(true, false), "returned");
        assert_eq!(clan_hall_deposit_outcome(true, true), "forfeited");
        assert_eq!(clan_hall_rent_fail_outcome(7), (true, false));
        assert_eq!(clan_hall_rent_fail_outcome(8), (false, true));
        assert!(clan_hall_auto_sale_triggered(0, 1, false, 0, 0));
        assert!(clan_hall_auto_sale_triggered(0, 1, true, 9999, 0));
        assert!(!clan_hall_auto_sale_triggered(0, 2, true, 0, 1000));
        assert!(!clan_hall_auto_sale_triggered(5, 1, true, 0, 1000));
        assert!(clan_hall_sale_cancel_locked(1000, 605_799));
        assert!(!clan_hall_sale_cancel_locked(1000, 605_800));
        assert_eq!(evaluate_clan_hall_rent(0, 500_000, 1, 1000, 605_799, 604_800), (false, false, false, 0));
        assert_eq!(evaluate_clan_hall_rent(0, 500_000, 1, 1000, 605_800, 604_800), (false, true, true, 1));
    }
}
