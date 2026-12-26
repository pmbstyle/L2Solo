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

/// Returns the weekly fee for a clan hall function `(kind, level)`.
#[inline]
pub fn clan_hall_function_fee(kind: &str, level: i64) -> Option<i64> {
    let fee = match (kind, level) {
        ("hp", 20) => 700,
        ("hp", 40) => 800,
        ("hp", 80) => 1000,
        ("hp", 100) => 1167,
        ("hp", 120) => 1500,
        ("hp", 140) => 1750,
        ("hp", 160) => 2000,
        ("hp", 180) => 2250,
        ("hp", 200) => 2500,
        ("hp", 220) => 3250,
        ("hp", 240) => 3750,
        ("hp", 260) => 4250,
        ("hp", 300) => 5167,
        ("mp", 5) => 2000,
        ("mp", 10) => 3750,
        ("mp", 15) => 6500,
        ("mp", 25) => 11250,
        ("mp", 30) => 13750,
        ("mp", 40) => 20000,
        ("exp", 5) => 3000,
        ("exp", 10) => 6000,
        ("exp", 15) => 9000,
        ("exp", 25) => 15000,
        ("exp", 30) => 18000,
        ("exp", 35) => 21000,
        ("exp", 40) => 23334,
        ("exp", 50) => 30000,
        ("support", 1) => 2500,
        ("support", 2) => 5000,
        ("support", 3) => 7000,
        ("support", 4) => 11000,
        ("support", 5) => 21000,
        ("support", 6) => 36000,
        ("support", 7) => 37000,
        ("support", 8) => 52000,
        _ => return None,
    };
    Some(fee)
}

/// Allowed non-zero levels for `(grade, kind)` clan hall functions.
#[inline]
pub fn clan_hall_grade_levels(grade: i64, kind: &str) -> &'static [i64] {
    match (grade, kind) {
        (1, "hp") => &[40, 100, 160],
        (1, "mp") => &[5, 15, 25],
        (1, "exp") => &[5, 15, 30],
        (1, "support") => &[1, 2, 4],
        (2, "hp") => &[80, 140, 200, 260],
        (2, "mp") => &[5, 15, 30],
        (2, "exp") => &[5, 15, 25, 40],
        (2, "support") => &[3, 4, 5],
        (3, "hp") => &[80, 120, 180, 240, 300],
        (3, "mp") => &[5, 15, 30, 40],
        (3, "exp") => &[15, 25, 35, 50],
        (3, "support") => &[3, 5, 7, 8],
        _ => &[],
    }
}

/// Outcome of configuring a clan hall function (`clan_hall.functions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanHallFunctionSetOutcome {
    pub ok: bool,
    pub enabled: bool,
    pub state_changed: bool,
    pub error: Option<&'static str>,
    pub fee: Option<i64>,
    pub service_due_at_delta_ms: i64,
    pub service_due_at_unchanged: bool,
}

/// Validates and evaluates a clan hall function configuration request.
/// Configuring or rejecting a function never shifts `service_due_at`.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn evaluate_clan_hall_function_set(
    manager_npc: bool,
    owner_clan: bool,
    leader: bool,
    service_due: bool,
    grade: i64,
    kind: &str,
    level: i64,
) -> ClanHallFunctionSetOutcome {
    let deny = |error: &'static str| ClanHallFunctionSetOutcome {
        ok: false,
        enabled: false,
        state_changed: false,
        error: Some(error),
        fee: None,
        service_due_at_delta_ms: 0,
        service_due_at_unchanged: true,
    };
    if !manager_npc || !owner_clan || !leader {
        return deny("not_authorized");
    }
    if !service_due {
        return deny("service_not_due");
    }
    let is_disable = level == 0;
    let fee = if is_disable {
        Some(0)
    } else {
        clan_hall_function_fee(kind, level)
    };
    let allowed = is_disable || clan_hall_grade_levels(grade, kind).contains(&level);
    let Some(fee_val) = fee.filter(|_| allowed) else {
        return deny("invalid_function");
    };
    ClanHallFunctionSetOutcome {
        ok: true,
        enabled: !is_disable,
        state_changed: true,
        error: None,
        fee: Some(fee_val),
        service_due_at_delta_ms: 0,
        service_due_at_unchanged: true,
    }
}

/// Evaluates whether the two-week rent reserve forces hall functions off.
/// Returns `(disable, reserve)`.
#[inline]
pub fn evaluate_clan_hall_reserve(spendable: i64, due: i64, weekly_rent: i64) -> (bool, i64) {
    let reserve_i128 = (weekly_rent.max(0) as i128) * 2;
    let disable = (spendable as i128) < (due.max(0) as i128) + reserve_i128;
    let reserve = reserve_i128.min(i64::MAX as i128) as i64;
    (disable, reserve)
}

/// Returns `true` when bidding on a new hall while the clan already holds an active bid
/// on a different clan hall (raising an existing bid on the same hall stays allowed).
#[inline]
pub fn clan_hall_multi_bid_blocked(previous_bid_on_hall: i64, has_any_active_bid: bool) -> bool {
    previous_bid_on_hall <= 0 && has_any_active_bid
}

/// Evaluates `(fee, regen_multiplier, exp_restore)` for a clan hall function.
/// In C4: HP/MP function levels denote percentage bonus (`1 + level / 100`),
/// EXP denotes percent of lost death EXP restored on hall restart (regen `1.0x`),
/// and support buffs do not modify regeneration rates.
#[inline]
pub fn evaluate_clan_hall_regen(kind: &str, level: i64) -> (Option<i64>, f64, i64) {
    let fee = clan_hall_function_fee(kind, level);
    if fee.is_none() || level <= 0 {
        return (fee, 1.0, 0);
    }
    match kind {
        "hp" | "mp" => (fee, 1.0 + (level as f64) / 100.0, 0),
        "exp" => (fee, 1.0, level),
        _ => (fee, 1.0, 0),
    }
}

/// Evaluates clan hall door toggle permission.
#[inline]
pub fn clan_hall_can_toggle_door(is_owner: bool) -> bool {
    is_owner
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

    #[test]
    fn clan_hall_functions_match_c4() {
        let ok = evaluate_clan_hall_function_set(true, true, true, true, 3, "hp", 180);
        assert!(
            ok.ok
                && ok.enabled
                && ok.state_changed
                && ok.fee == Some(2250)
                && ok.error.is_none()
                && ok.service_due_at_delta_ms == 0
                && ok.service_due_at_unchanged
        );
        let dis = evaluate_clan_hall_function_set(true, true, true, true, 3, "hp", 0);
        assert!(dis.ok && !dis.enabled && dis.fee == Some(0));
        assert_eq!(evaluate_clan_hall_function_set(false, true, true, true, 3, "hp", 180).error, Some("not_authorized"));
        assert_eq!(evaluate_clan_hall_function_set(true, true, true, false, 3, "hp", 180).error, Some("service_not_due"));
        assert_eq!(evaluate_clan_hall_function_set(true, true, true, true, 1, "hp", 180).error, Some("invalid_function"));
        assert_eq!(evaluate_clan_hall_function_set(true, true, true, true, 3, "hp", 999).error, Some("invalid_function"));
        assert_eq!(evaluate_clan_hall_reserve(999_999, 100_000, 500_000), (true, 1_000_000));
        assert_eq!(evaluate_clan_hall_reserve(1_100_000, 100_000, 500_000), (false, 1_000_000));
        assert_eq!(evaluate_clan_hall_regen("hp", 20), (Some(700), 1.2, 0));
        assert_eq!(evaluate_clan_hall_regen("hp", 180), (Some(2250), 2.8, 0));
        assert_eq!(evaluate_clan_hall_regen("hp", 200), (Some(2500), 3.0, 0));
        assert_eq!(evaluate_clan_hall_regen("hp", 300), (Some(5167), 4.0, 0));
        assert_eq!(evaluate_clan_hall_regen("mp", 30), (Some(13750), 1.3, 0));
        assert_eq!(evaluate_clan_hall_regen("mp", 40), (Some(20000), 1.4, 0));
        assert_eq!(evaluate_clan_hall_regen("exp", 50), (Some(30000), 1.0, 50));
        assert_eq!(evaluate_clan_hall_regen("support", 8), (Some(52000), 1.0, 0));
        assert_eq!(evaluate_clan_hall_regen("hp", 0), (None, 1.0, 0));
        assert_eq!(evaluate_clan_hall_regen("hp", 999), (None, 1.0, 0));
        assert!(clan_hall_multi_bid_blocked(0, true));
        assert!(!clan_hall_multi_bid_blocked(0, false));
        assert!(!clan_hall_multi_bid_blocked(20_000_000, true));
        assert!(clan_hall_can_toggle_door(true));
        assert!(!clan_hall_can_toggle_door(false));
    }
}
