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

/// Wire packet emission plan for clan hall door AOI arrival and state transitions
/// (`DoorInfo` `0x4c` and `DoorStatusUpdate` `0x4d`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanHallDoorPacketPlan {
    pub send_door_info_0x4c: bool,
    pub send_status_update_0x4d: bool,
}

/// Plans whether `DoorInfo` (`0x4c`) and/or `DoorStatusUpdate` (`0x4d`) must be emitted
/// for a clan hall door either on player AOI arrival or on a door open/close toggle.
#[inline]
pub const fn plan_clan_hall_door_packets(
    is_aoi_arrival: bool,
    prev_open: bool,
    next_open: bool,
) -> ClanHallDoorPacketPlan {
    if is_aoi_arrival {
        ClanHallDoorPacketPlan {
            send_door_info_0x4c: true,
            send_status_update_0x4d: true,
        }
    } else {
        ClanHallDoorPacketPlan {
            send_door_info_0x4c: false,
            send_status_update_0x4d: prev_open != next_open,
        }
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
        ("mp", 25) => 12000,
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
        ("support", 3) => 5000,
        ("support", 4) => 11000,
        ("support", 5) => 21000,
        ("support", 6) => 36000,
        ("support", 7) => 37000,
        ("support", 8) => 52000,
        ("teleport", 1) => 7000,
        ("teleport", 2) => 14000,
        ("item", 1) => 3000,
        ("item", 2) => 7000,
        ("item", 3) => 14000,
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
        (3, "hp") | (31 | 32 | 33, "hp") => &[80, 120, 180, 240, 300],
        (3, "mp") | (31 | 32 | 33, "mp") => &[5, 15, 30, 40],
        (3, "exp") | (31 | 32 | 33, "exp") => &[15, 25, 35, 50],
        (3, "support") | (31 | 32 | 33, "support") => &[3, 5, 7, 8],
        (1 | 2 | 3 | 31 | 32 | 33, "teleport") => &[1, 2],
        (1 | 2, "item") => &[1, 2],
        (3 | 31 | 32 | 33, "item") => &[1, 2, 3],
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

/// Canonical C4 residence decoration function family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClanHallDecoKind {
    HpRegen,
    MpRegen,
    ExpRestore,
    Teleport,
    Support,
}

/// Canonical C4 residence decoration catalog entry (clan halls and castles).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanHallDecoDef {
    pub id: u32,
    pub name: &'static str,
    pub kind: ClanHallDecoKind,
    pub level: i64,
    pub depth: u8,
    pub period_days: u8,
    /// Regeneration/restoration percentage (e.g. `120` = `1.20x` HP regen, `45` = `45%` EXP restore).
    pub multiplier_pct: i64,
    pub fee: i64,
}

pub const CLAN_HALL_DECOS: &[ClanHallDecoDef] = &[
    ClanHallDecoDef { id: 1, name: "fireplace_12", kind: ClanHallDecoKind::HpRegen, level: 1, depth: 1, period_days: 1, multiplier_pct: 120, fee: 700 },
    ClanHallDecoDef { id: 2, name: "fireplace_14", kind: ClanHallDecoKind::HpRegen, level: 2, depth: 1, period_days: 1, multiplier_pct: 140, fee: 800 },
    ClanHallDecoDef { id: 3, name: "fireplace_16", kind: ClanHallDecoKind::HpRegen, level: 3, depth: 1, period_days: 1, multiplier_pct: 160, fee: 900 },
    ClanHallDecoDef { id: 4, name: "fireplace_18", kind: ClanHallDecoKind::HpRegen, level: 4, depth: 1, period_days: 1, multiplier_pct: 180, fee: 1000 },
    ClanHallDecoDef { id: 5, name: "fireplace_20", kind: ClanHallDecoKind::HpRegen, level: 5, depth: 1, period_days: 3, multiplier_pct: 200, fee: 3500 },
    ClanHallDecoDef { id: 6, name: "fireplace_22", kind: ClanHallDecoKind::HpRegen, level: 6, depth: 1, period_days: 1, multiplier_pct: 220, fee: 1500 },
    ClanHallDecoDef { id: 7, name: "fireplace_24", kind: ClanHallDecoKind::HpRegen, level: 7, depth: 1, period_days: 1, multiplier_pct: 240, fee: 1750 },
    ClanHallDecoDef { id: 8, name: "fireplace_26", kind: ClanHallDecoKind::HpRegen, level: 8, depth: 2, period_days: 1, multiplier_pct: 260, fee: 2000 },
    ClanHallDecoDef { id: 9, name: "fireplace_28", kind: ClanHallDecoKind::HpRegen, level: 9, depth: 1, period_days: 1, multiplier_pct: 280, fee: 2250 },
    ClanHallDecoDef { id: 10, name: "fireplace_30", kind: ClanHallDecoKind::HpRegen, level: 10, depth: 2, period_days: 3, multiplier_pct: 300, fee: 7500 },
    ClanHallDecoDef { id: 11, name: "fireplace_32", kind: ClanHallDecoKind::HpRegen, level: 11, depth: 1, period_days: 1, multiplier_pct: 320, fee: 3250 },
    ClanHallDecoDef { id: 12, name: "fireplace_34", kind: ClanHallDecoKind::HpRegen, level: 12, depth: 2, period_days: 1, multiplier_pct: 340, fee: 3750 },
    ClanHallDecoDef { id: 13, name: "fireplace_36", kind: ClanHallDecoKind::HpRegen, level: 13, depth: 2, period_days: 1, multiplier_pct: 360, fee: 4250 },
    ClanHallDecoDef { id: 14, name: "fireplace_38", kind: ClanHallDecoKind::HpRegen, level: 14, depth: 1, period_days: 1, multiplier_pct: 380, fee: 4750 },
    ClanHallDecoDef { id: 15, name: "fireplace_40", kind: ClanHallDecoKind::HpRegen, level: 15, depth: 2, period_days: 3, multiplier_pct: 400, fee: 15500 },
    ClanHallDecoDef { id: 16, name: "fireplace_42", kind: ClanHallDecoKind::HpRegen, level: 16, depth: 1, period_days: 1, multiplier_pct: 420, fee: 6250 },
    ClanHallDecoDef { id: 17, name: "fireplace_44", kind: ClanHallDecoKind::HpRegen, level: 17, depth: 1, period_days: 1, multiplier_pct: 440, fee: 7000 },
    ClanHallDecoDef { id: 18, name: "fireplace_46", kind: ClanHallDecoKind::HpRegen, level: 18, depth: 1, period_days: 1, multiplier_pct: 460, fee: 7750 },
    ClanHallDecoDef { id: 19, name: "fireplace_48", kind: ClanHallDecoKind::HpRegen, level: 19, depth: 1, period_days: 1, multiplier_pct: 480, fee: 8500 },
    ClanHallDecoDef { id: 20, name: "fireplace_50", kind: ClanHallDecoKind::HpRegen, level: 20, depth: 2, period_days: 3, multiplier_pct: 500, fee: 26500 },
    ClanHallDecoDef { id: 21, name: "rug_105", kind: ClanHallDecoKind::MpRegen, level: 1, depth: 1, period_days: 1, multiplier_pct: 105, fee: 2000 },
    ClanHallDecoDef { id: 22, name: "rug_110", kind: ClanHallDecoKind::MpRegen, level: 2, depth: 1, period_days: 2, multiplier_pct: 110, fee: 7500 },
    ClanHallDecoDef { id: 23, name: "rug_115", kind: ClanHallDecoKind::MpRegen, level: 3, depth: 1, period_days: 1, multiplier_pct: 115, fee: 6500 },
    ClanHallDecoDef { id: 24, name: "rug_120", kind: ClanHallDecoKind::MpRegen, level: 4, depth: 2, period_days: 2, multiplier_pct: 120, fee: 17000 },
    ClanHallDecoDef { id: 25, name: "rug_125", kind: ClanHallDecoKind::MpRegen, level: 5, depth: 2, period_days: 1, multiplier_pct: 125, fee: 12000 },
    ClanHallDecoDef { id: 26, name: "rug_130", kind: ClanHallDecoKind::MpRegen, level: 6, depth: 2, period_days: 2, multiplier_pct: 130, fee: 27500 },
    ClanHallDecoDef { id: 27, name: "rug_135", kind: ClanHallDecoKind::MpRegen, level: 7, depth: 1, period_days: 1, multiplier_pct: 135, fee: 18500 },
    ClanHallDecoDef { id: 28, name: "rug_140", kind: ClanHallDecoKind::MpRegen, level: 8, depth: 2, period_days: 2, multiplier_pct: 140, fee: 40000 },
    ClanHallDecoDef { id: 29, name: "rug_145", kind: ClanHallDecoKind::MpRegen, level: 9, depth: 1, period_days: 1, multiplier_pct: 145, fee: 26000 },
    ClanHallDecoDef { id: 30, name: "rug_150", kind: ClanHallDecoKind::MpRegen, level: 10, depth: 2, period_days: 2, multiplier_pct: 150, fee: 55000 },
    ClanHallDecoDef { id: 33, name: "chandelier_05", kind: ClanHallDecoKind::ExpRestore, level: 1, depth: 1, period_days: 1, multiplier_pct: 5, fee: 3000 },
    ClanHallDecoDef { id: 34, name: "chandelier_10", kind: ClanHallDecoKind::ExpRestore, level: 2, depth: 1, period_days: 1, multiplier_pct: 10, fee: 6000 },
    ClanHallDecoDef { id: 35, name: "chandelier_15", kind: ClanHallDecoKind::ExpRestore, level: 3, depth: 1, period_days: 1, multiplier_pct: 15, fee: 9000 },
    ClanHallDecoDef { id: 36, name: "chandelier_20", kind: ClanHallDecoKind::ExpRestore, level: 4, depth: 1, period_days: 3, multiplier_pct: 20, fee: 35000 },
    ClanHallDecoDef { id: 37, name: "chandelier_25", kind: ClanHallDecoKind::ExpRestore, level: 5, depth: 2, period_days: 1, multiplier_pct: 25, fee: 15000 },
    ClanHallDecoDef { id: 38, name: "chandelier_30", kind: ClanHallDecoKind::ExpRestore, level: 6, depth: 2, period_days: 1, multiplier_pct: 30, fee: 18000 },
    ClanHallDecoDef { id: 39, name: "chandelier_35", kind: ClanHallDecoKind::ExpRestore, level: 7, depth: 2, period_days: 1, multiplier_pct: 35, fee: 21000 },
    ClanHallDecoDef { id: 40, name: "chandelier_40", kind: ClanHallDecoKind::ExpRestore, level: 8, depth: 2, period_days: 3, multiplier_pct: 40, fee: 70000 },
    ClanHallDecoDef { id: 41, name: "chandelier_45", kind: ClanHallDecoKind::ExpRestore, level: 9, depth: 1, period_days: 1, multiplier_pct: 45, fee: 27000 },
    ClanHallDecoDef { id: 42, name: "chandelier_50", kind: ClanHallDecoKind::ExpRestore, level: 10, depth: 2, period_days: 1, multiplier_pct: 50, fee: 30000 },
    ClanHallDecoDef { id: 43, name: "chandelier_55", kind: ClanHallDecoKind::ExpRestore, level: 11, depth: 1, period_days: 1, multiplier_pct: 55, fee: 33000 },
    ClanHallDecoDef { id: 44, name: "chandelier_60", kind: ClanHallDecoKind::ExpRestore, level: 12, depth: 2, period_days: 3, multiplier_pct: 60, fee: 105000 },
    ClanHallDecoDef { id: 45, name: "mirror_1", kind: ClanHallDecoKind::Teleport, level: 1, depth: 1, period_days: 7, multiplier_pct: 0, fee: 7000 },
    ClanHallDecoDef { id: 46, name: "mirror_2", kind: ClanHallDecoKind::Teleport, level: 2, depth: 2, period_days: 3, multiplier_pct: 0, fee: 6000 },
    ClanHallDecoDef { id: 47, name: "mirror_3", kind: ClanHallDecoKind::Teleport, level: 3, depth: 2, period_days: 2, multiplier_pct: 0, fee: 6000 },
    ClanHallDecoDef { id: 48, name: "mirror_4", kind: ClanHallDecoKind::Teleport, level: 4, depth: 2, period_days: 2, multiplier_pct: 0, fee: 8000 },
    ClanHallDecoDef { id: 55, name: "bunting_1", kind: ClanHallDecoKind::Support, level: 1, depth: 1, period_days: 1, multiplier_pct: 0, fee: 2500 },
    ClanHallDecoDef { id: 56, name: "bunting_2", kind: ClanHallDecoKind::Support, level: 2, depth: 2, period_days: 1, multiplier_pct: 0, fee: 5000 },
    ClanHallDecoDef { id: 57, name: "bunting_3", kind: ClanHallDecoKind::Support, level: 3, depth: 1, period_days: 1, multiplier_pct: 0, fee: 5000 },
    ClanHallDecoDef { id: 58, name: "bunting_4", kind: ClanHallDecoKind::Support, level: 4, depth: 2, period_days: 1, multiplier_pct: 0, fee: 11000 },
    ClanHallDecoDef { id: 59, name: "bunting_5", kind: ClanHallDecoKind::Support, level: 5, depth: 2, period_days: 1, multiplier_pct: 0, fee: 21000 },
    ClanHallDecoDef { id: 60, name: "bunting_6", kind: ClanHallDecoKind::Support, level: 6, depth: 2, period_days: 1, multiplier_pct: 0, fee: 36000 },
    ClanHallDecoDef { id: 61, name: "bunting_7", kind: ClanHallDecoKind::Support, level: 7, depth: 2, period_days: 1, multiplier_pct: 0, fee: 37000 },
    ClanHallDecoDef { id: 62, name: "bunting_8", kind: ClanHallDecoKind::Support, level: 8, depth: 2, period_days: 1, multiplier_pct: 0, fee: 52000 },
    ClanHallDecoDef { id: 63, name: "bunting_9", kind: ClanHallDecoKind::Support, level: 9, depth: 2, period_days: 1, multiplier_pct: 0, fee: 67000 },
    ClanHallDecoDef { id: 74, name: "steward_hpregen_1", kind: ClanHallDecoKind::HpRegen, level: 25, depth: 1, period_days: 7, multiplier_pct: 400, fee: 12000 },
    ClanHallDecoDef { id: 75, name: "steward_hpregen_2", kind: ClanHallDecoKind::HpRegen, level: 30, depth: 1, period_days: 7, multiplier_pct: 500, fee: 20000 },
    ClanHallDecoDef { id: 76, name: "steward_mpregen_1", kind: ClanHallDecoKind::MpRegen, level: 18, depth: 1, period_days: 7, multiplier_pct: 140, fee: 45000 },
    ClanHallDecoDef { id: 77, name: "steward_mpregen_2", kind: ClanHallDecoKind::MpRegen, level: 20, depth: 1, period_days: 7, multiplier_pct: 150, fee: 65000 },
    ClanHallDecoDef { id: 78, name: "steward_xpregen_1", kind: ClanHallDecoKind::ExpRestore, level: 19, depth: 1, period_days: 7, multiplier_pct: 45, fee: 63000 },
    ClanHallDecoDef { id: 79, name: "steward_xpregen_2", kind: ClanHallDecoKind::ExpRestore, level: 20, depth: 1, period_days: 7, multiplier_pct: 50, fee: 70000 },
    ClanHallDecoDef { id: 80, name: "steward_teleport_1", kind: ClanHallDecoKind::Teleport, level: 11, depth: 1, period_days: 7, multiplier_pct: 0, fee: 1000 },
    ClanHallDecoDef { id: 81, name: "steward_teleport_2", kind: ClanHallDecoKind::Teleport, level: 12, depth: 1, period_days: 7, multiplier_pct: 0, fee: 10000 },
    ClanHallDecoDef { id: 83, name: "steward_buff_1", kind: ClanHallDecoKind::Support, level: 15, depth: 1, period_days: 7, multiplier_pct: 0, fee: 49000 },
    ClanHallDecoDef { id: 84, name: "steward_buff_2", kind: ClanHallDecoKind::Support, level: 18, depth: 1, period_days: 7, multiplier_pct: 0, fee: 120000 },
];

/// Looks up a canonical C4 residence decoration definition by ID.
#[inline]
pub fn clan_hall_deco_by_id(id: u32) -> Option<&'static ClanHallDecoDef> {
    CLAN_HALL_DECOS.iter().find(|d| d.id == id)
}

/// Looks up a canonical C4 residence decoration definition by internal name.
#[inline]
pub fn clan_hall_deco_by_name(name: &str) -> Option<&'static ClanHallDecoDef> {
    CLAN_HALL_DECOS.iter().find(|d| d.name == name)
}

/// Maps a clan hall function `(kind, level)` to its matching canonical C4 decoration entry.
#[inline]
pub fn clan_hall_deco_for_function(kind: &str, level: i64) -> Option<&'static ClanHallDecoDef> {
    if level <= 0 {
        return None;
    }
    match kind {
        "hp" => {
            let pct = 100_i64.checked_add(level)?;
            CLAN_HALL_DECOS
                .iter()
                .find(|d| d.kind == ClanHallDecoKind::HpRegen && d.multiplier_pct == pct && d.period_days == 1)
                .or_else(|| {
                    CLAN_HALL_DECOS
                        .iter()
                        .find(|d| d.kind == ClanHallDecoKind::HpRegen && d.multiplier_pct == pct)
                })
        }
        "mp" => {
            let pct = 100_i64.checked_add(level)?;
            CLAN_HALL_DECOS
                .iter()
                .find(|d| d.kind == ClanHallDecoKind::MpRegen && d.multiplier_pct == pct && d.period_days == 1)
                .or_else(|| {
                    CLAN_HALL_DECOS
                        .iter()
                        .find(|d| d.kind == ClanHallDecoKind::MpRegen && d.multiplier_pct == pct)
                })
        }
        "exp" => CLAN_HALL_DECOS
            .iter()
            .find(|d| d.kind == ClanHallDecoKind::ExpRestore && d.multiplier_pct == level && d.period_days == 1)
            .or_else(|| {
                CLAN_HALL_DECOS
                    .iter()
                    .find(|d| d.kind == ClanHallDecoKind::ExpRestore && d.multiplier_pct == level)
            }),
        "teleport" => match level {
            1 => clan_hall_deco_by_id(45),
            2 => clan_hall_deco_by_id(46),
            _ => None,
        },
        "support" => CLAN_HALL_DECOS
            .iter()
            .find(|d| d.kind == ClanHallDecoKind::Support && d.level == level && d.period_days == 1),
        _ => None,
    }
}

/// Returns canonical `(advance_fee, period_days)` billing terms for a clan hall
/// function `(kind, level)` using the 1/2/3/7-day decoration cycle catalog.
#[inline]
pub fn clan_hall_function_billing_spec(kind: &str, level: i64) -> Option<(i64, i64)> {
    if level <= 0 {
        return None;
    }
    if kind == "item" {
        return clan_hall_function_fee(kind, level).map(|fee| (fee, 1));
    }
    clan_hall_deco_for_function(kind, level)
        .map(|d| (d.fee, i64::from(d.period_days)))
        .or_else(|| clan_hall_function_fee(kind, level).map(|fee| (fee, 1)))
}

/// Computes the paid-through epoch timestamp (seconds) after paying one billing cycle.
#[inline]
pub fn clan_hall_function_due_sec(now_sec: i64, period_days: i64) -> i64 {
    now_sec.saturating_add(period_days.max(1).saturating_mul(CLAN_HALL_DAY_SEC))
}

/// Evaluates whether an advance clan hall function fee can be paid from `spendable`.
/// Returns `(payable, remaining_adena)`.
#[inline]
pub fn evaluate_clan_hall_function_advance_charge(spendable: i64, fee: i64) -> (bool, i64) {
    if fee < 0 || spendable < fee {
        (false, spendable)
    } else {
        (true, spendable - fee)
    }
}

/// Canonical C4 Clan Hall teleport destination entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanHallTeleportDest {
    pub id: u32,
    pub min_level: i64,
    pub name: &'static str,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub fee: i64,
}

const GLUDIO_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Center of Gludio Castle Town", x: -14393, y: 123671, z: -3144, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "North of Gludio Castle Town", x: -11817, y: 123652, z: -3079, fee: 0 },
    ClanHallTeleportDest { id: 3, min_level: 1, name: "East of Gludio Castle Town", x: -16796, y: 124108, z: -3127, fee: 0 },
    ClanHallTeleportDest { id: 4, min_level: 1, name: "South of Gludio Castle Town", x: -14207, y: 126547, z: -3151, fee: 0 },
    ClanHallTeleportDest { id: 5, min_level: 1, name: "West of Gludio Castle Town", x: -14591, y: 121024, z: -2990, fee: 0 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Neutral Zone", x: -10612, y: 75881, z: -3592, fee: 500 },
    ClanHallTeleportDest { id: 7, min_level: 2, name: "Ruins of Despair", x: -20767, y: 136437, z: -3923, fee: 500 },
    ClanHallTeleportDest { id: 8, min_level: 2, name: "Fellmere Harvest Grounds", x: -68668, y: 115407, z: -3600, fee: 500 },
    ClanHallTeleportDest { id: 9, min_level: 2, name: "Ruins of Agony", x: -41055, y: 122647, z: -2889, fee: 500 },
    ClanHallTeleportDest { id: 10, min_level: 2, name: "Abandoned Camp", x: -49756, y: 146951, z: -2828, fee: 500 },
    ClanHallTeleportDest { id: 11, min_level: 2, name: "The Ruins Bend", x: -32664, y: 148626, z: -3956, fee: 500 },
    ClanHallTeleportDest { id: 12, min_level: 2, name: "The Ant Nest", x: -14913, y: 170017, z: -2893, fee: 500 },
    ClanHallTeleportDest { id: 13, min_level: 2, name: "Western Pathway to the Wasteland", x: -47506, y: 179572, z: -3669, fee: 500 },
    ClanHallTeleportDest { id: 14, min_level: 2, name: "South Pathway to the Wasteland", x: -17279, y: 208954, z: -3664, fee: 500 },
    ClanHallTeleportDest { id: 15, min_level: 2, name: "Wasteland", x: -16019, y: 193365, z: -4488, fee: 500 },
    ClanHallTeleportDest { id: 16, min_level: 2, name: "East Gate of Ant Nest", x: -10875, y: 175962, z: -4152, fee: 500 },
    ClanHallTeleportDest { id: 17, min_level: 2, name: "West Gate of Ant Nest", x: -25899, y: 172857, z: -4186, fee: 500 },
    ClanHallTeleportDest { id: 18, min_level: 2, name: "Cruma Marshlands", x: 24520, y: 128856, z: -3624, fee: 500 },
    ClanHallTeleportDest { id: 19, min_level: 2, name: "Altar of Rites", x: -44311, y: 78617, z: -3744, fee: 500 },
    ClanHallTeleportDest { id: 20, min_level: 2, name: "Dark Waterfall", x: -10026, y: 57768, z: -3648, fee: 500 },
];

const GLUDIN_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Center of Gludin Village", x: -82445, y: 150788, z: -3129, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "North of Gludin Village", x: -83331, y: 148563, z: -3148, fee: 0 },
    ClanHallTeleportDest { id: 3, min_level: 1, name: "East of Gludin Village", x: -78405, y: 152723, z: -3181, fee: 0 },
    ClanHallTeleportDest { id: 4, min_level: 1, name: "South of Gludin Village", x: -77460, y: 155995, z: -3194, fee: 0 },
    ClanHallTeleportDest { id: 5, min_level: 1, name: "West of Gludin Village", x: -85138, y: 152749, z: -3160, fee: 0 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Neutral Zone", x: -10612, y: 75881, z: -3592, fee: 500 },
    ClanHallTeleportDest { id: 7, min_level: 2, name: "Necropolis of Sacrifice", x: -36961, y: 201895, z: -2760, fee: 500 },
    ClanHallTeleportDest { id: 8, min_level: 2, name: "Oracle of Dusk", x: -93453, y: 89814, z: -3240, fee: 500 },
    ClanHallTeleportDest { id: 9, min_level: 2, name: "Oracle of Dawn", x: -85329, y: 106369, z: -3603, fee: 500 },
    ClanHallTeleportDest { id: 10, min_level: 2, name: "Fellmere Harvest Grounds", x: -68668, y: 115407, z: -3600, fee: 500 },
    ClanHallTeleportDest { id: 11, min_level: 2, name: "Ruins of Agony", x: -41055, y: 122647, z: -2889, fee: 500 },
    ClanHallTeleportDest { id: 12, min_level: 2, name: "Abandoned Camp", x: -49756, y: 146951, z: -2828, fee: 500 },
    ClanHallTeleportDest { id: 13, min_level: 2, name: "Forgotten Temple", x: -52369, y: 191259, z: -3610, fee: 500 },
    ClanHallTeleportDest { id: 14, min_level: 2, name: "The Ant Nest", x: -14913, y: 170017, z: -2893, fee: 500 },
    ClanHallTeleportDest { id: 15, min_level: 2, name: "Western Pathway to the Wasteland", x: -47506, y: 179572, z: -3669, fee: 500 },
    ClanHallTeleportDest { id: 16, min_level: 2, name: "South Pathway to the Wasteland", x: -17279, y: 208954, z: -3664, fee: 500 },
    ClanHallTeleportDest { id: 17, min_level: 2, name: "Wasteland", x: -16019, y: 193365, z: -4488, fee: 500 },
    ClanHallTeleportDest { id: 18, min_level: 2, name: "East Gate of Ant Nest", x: -10875, y: 175962, z: -4152, fee: 500 },
    ClanHallTeleportDest { id: 19, min_level: 2, name: "West Gate of Ant Nest", x: -25899, y: 172857, z: -4186, fee: 500 },
    ClanHallTeleportDest { id: 20, min_level: 2, name: "Altar of Rites", x: -44311, y: 78617, z: -3744, fee: 500 },
];

const DION_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Center of Dion Castle Town", x: 19025, y: 145245, z: -3107, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "North of Dion Castle Town", x: 21511, y: 145866, z: -3153, fee: 0 },
    ClanHallTeleportDest { id: 3, min_level: 1, name: "East of Dion Castle Town", x: 18891, y: 142365, z: -3051, fee: 0 },
    ClanHallTeleportDest { id: 4, min_level: 1, name: "South of Dion Castle Town", x: 17394, y: 147593, z: -3129, fee: 0 },
    ClanHallTeleportDest { id: 5, min_level: 1, name: "West of Dion Castle Town", x: 16582, y: 144130, z: -2960, fee: 0 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Cruma Marshlands", x: 24520, y: 128856, z: -3624, fee: 500 },
    ClanHallTeleportDest { id: 7, min_level: 2, name: "Plains of Dion", x: 9980, y: 173167, z: -3734, fee: 500 },
    ClanHallTeleportDest { id: 8, min_level: 2, name: "Pirate Tunnel", x: 37051, y: 186918, z: -3056, fee: 500 },
    ClanHallTeleportDest { id: 9, min_level: 2, name: "Pilgrim's Necropolis", x: 46428, y: 127157, z: -3745, fee: 500 },
    ClanHallTeleportDest { id: 10, min_level: 2, name: "Execution Ground", x: 41985, y: 147314, z: -3724, fee: 500 },
    ClanHallTeleportDest { id: 11, min_level: 2, name: "Giran Territory", x: 69373, y: 155208, z: -3746, fee: 500 },
    ClanHallTeleportDest { id: 12, min_level: 2, name: "Cruma Tower", x: 16688, y: 113242, z: -3576, fee: 500 },
    ClanHallTeleportDest { id: 13, min_level: 2, name: "East Gate of Ant Nest", x: -10875, y: 175962, z: -4152, fee: 500 },
    ClanHallTeleportDest { id: 14, min_level: 2, name: "The Ant Nest", x: -14913, y: 170017, z: -2893, fee: 500 },
];

const GIRAN_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Center of Giran Castle Town", x: 81749, y: 149171, z: -3464, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "North of Giran Castle Town", x: 81525, y: 143821, z: -3528, fee: 0 },
    ClanHallTeleportDest { id: 3, min_level: 1, name: "East of Giran Castle Town", x: 88342, y: 147329, z: -3400, fee: 0 },
    ClanHallTeleportDest { id: 4, min_level: 1, name: "South of Giran Castle Town", x: 81548, y: 152633, z: -3528, fee: 0 },
    ClanHallTeleportDest { id: 5, min_level: 1, name: "West of Giran Castle Town", x: 77305, y: 148636, z: -3592, fee: 0 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Gorgon Flower Garden", x: 113553, y: 134813, z: -3540, fee: 500 },
    ClanHallTeleportDest { id: 7, min_level: 2, name: "Breka's Stronghold", x: 85546, y: 131328, z: -3672, fee: 500 },
    ClanHallTeleportDest { id: 8, min_level: 2, name: "Devil's Isle", x: 43408, y: 206881, z: -3752, fee: 500 },
    ClanHallTeleportDest { id: 9, min_level: 2, name: "Dragon Valley", x: 122824, y: 110836, z: -3720, fee: 500 },
    ClanHallTeleportDest { id: 10, min_level: 2, name: "Death Pass", x: 73024, y: 118485, z: -3720, fee: 500 },
    ClanHallTeleportDest { id: 11, min_level: 2, name: "Tanor Canyon", x: 59170, y: 164817, z: -2856, fee: 500 },
];

const ADEN_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Town of Aden", x: 147450, y: 28081, z: -2294, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "Aden Castle Town - East Gate", x: 151950, y: 25094, z: -2172, fee: 0 },
    ClanHallTeleportDest { id: 3, min_level: 1, name: "Aden Castle Town - West Gate", x: 142593, y: 26344, z: -2425, fee: 0 },
    ClanHallTeleportDest { id: 4, min_level: 1, name: "Aden Castle Town - South Gate", x: 147503, y: 32299, z: -2501, fee: 0 },
    ClanHallTeleportDest { id: 5, min_level: 1, name: "Aden Castle Town - North Gate", x: 147465, y: 20737, z: -2130, fee: 0 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Ancient Battleground", x: 106517, y: -2871, z: -3454, fee: 500 },
    ClanHallTeleportDest { id: 7, min_level: 2, name: "Northern Pathway of the Enchanted Valley", x: 104426, y: 33746, z: -3825, fee: 500 },
    ClanHallTeleportDest { id: 8, min_level: 2, name: "Southern Pathway of the Enchanted Valley", x: 124904, y: 61992, z: -3973, fee: 500 },
    ClanHallTeleportDest { id: 9, min_level: 2, name: "Hunters Village", x: 123126, y: 79699, z: -2311, fee: 500 },
    ClanHallTeleportDest { id: 10, min_level: 2, name: "Blazing Swamp - West Entrance", x: 135051, y: -10405, z: -4102, fee: 500 },
    ClanHallTeleportDest { id: 11, min_level: 2, name: "Blazing Swamp - East Entrance", x: 159676, y: -13544, z: -2832, fee: 500 },
    ClanHallTeleportDest { id: 12, min_level: 2, name: "Plains of Glory", x: 133164, y: 14036, z: -3888, fee: 500 },
    ClanHallTeleportDest { id: 13, min_level: 2, name: "Plains of Fierce Battle", x: 153757, y: 8905, z: -4024, fee: 500 },
    ClanHallTeleportDest { id: 14, min_level: 2, name: "The Forest of Mirrors - Northwest Entrance", x: 134310, y: 71976, z: -3298, fee: 500 },
    ClanHallTeleportDest { id: 15, min_level: 2, name: "The Front of Anghel Waterfall", x: 163341, y: 91374, z: -3320, fee: 500 },
    ClanHallTeleportDest { id: 16, min_level: 2, name: "Devastated Castle - South Entrance", x: 181726, y: -7524, z: -3464, fee: 500 },
    ClanHallTeleportDest { id: 17, min_level: 2, name: "Devastated Castle - West Entrance", x: 168779, y: -18790, z: -3184, fee: 500 },
    ClanHallTeleportDest { id: 18, min_level: 2, name: "The Cemetery - North Entrance", x: 175191, y: 4082, z: -2863, fee: 500 },
    ClanHallTeleportDest { id: 19, min_level: 2, name: "The Cemetery - South Entrance", x: 175432, y: 30299, z: -3773, fee: 500 },
    ClanHallTeleportDest { id: 20, min_level: 2, name: "The Cemetery - West Entrance", x: 166502, y: 20284, z: -3328, fee: 500 },
    ClanHallTeleportDest { id: 21, min_level: 2, name: "The Cemetery - East Entrance", x: 184816, y: 20901, z: -3168, fee: 500 },
    ClanHallTeleportDest { id: 22, min_level: 2, name: "Forsaken Plains", x: 165975, y: 37584, z: -3592, fee: 500 },
    ClanHallTeleportDest { id: 23, min_level: 2, name: "Tower of Insolence", x: 109254, y: 17317, z: -5160, fee: 500 },
    ClanHallTeleportDest { id: 24, min_level: 2, name: "The Giant's Cave", x: 174475, y: 52803, z: -4360, fee: 500 },
];

const GODDARD_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Goddard Castle Town - Square", x: 147728, y: -56331, z: -2776, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "Goddard Castle Town - North Entrance", x: 147731, y: -58930, z: -2976, fee: 0 },
    ClanHallTeleportDest { id: 3, min_level: 1, name: "Goddard Castle Town - East Entrance", x: 150561, y: -57489, z: -2976, fee: 0 },
    ClanHallTeleportDest { id: 4, min_level: 1, name: "Goddard Castle Town - West Entrance", x: 144866, y: -57464, z: -2976, fee: 0 },
    ClanHallTeleportDest { id: 5, min_level: 2, name: "Path to Varka Silenos Outpost", x: 125740, y: -40864, z: -3736, fee: 500 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Forge of the Gods", x: 168902, y: -116703, z: -2417, fee: 500 },
    ClanHallTeleportDest { id: 7, min_level: 2, name: "Wall of Argos", x: 164564, y: -48145, z: -3536, fee: 500 },
    ClanHallTeleportDest { id: 8, min_level: 2, name: "Hot Springs", x: 144880, y: -113468, z: -2560, fee: 500 },
    ClanHallTeleportDest { id: 9, min_level: 2, name: "Ketra Orc Outpost", x: 146990, y: -67128, z: -3640, fee: 500 },
    ClanHallTeleportDest { id: 10, min_level: 2, name: "Border Outpost", x: 157560, y: -33269, z: -3320, fee: 500 },
    ClanHallTeleportDest { id: 11, min_level: 2, name: "Border Outpost 2", x: 125381, y: -33536, z: -3848, fee: 500 },
    ClanHallTeleportDest { id: 12, min_level: 2, name: "Garden of Beasts", x: 129138, y: -60864, z: -3576, fee: 500 },
    ClanHallTeleportDest { id: 13, min_level: 2, name: "Devil's Pass", x: 106849, y: -62061, z: -2968, fee: 500 },
];

const BANDITS_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Border Outpost", x: 109721, y: -7394, z: -2800, fee: 500 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "Sea of Spores", x: 64531, y: 22947, z: -3792, fee: 500 },
    ClanHallTeleportDest { id: 3, min_level: 1, name: "Ancient Battleground", x: 118509, y: -4779, z: -4000, fee: 500 },
    ClanHallTeleportDest { id: 4, min_level: 1, name: "Northern Pathway of the Enchanted Valley", x: 104494, y: 33709, z: -3760, fee: 500 },
    ClanHallTeleportDest { id: 5, min_level: 1, name: "Ivory Tower", x: 85391, y: 16228, z: -3640, fee: 500 },
    ClanHallTeleportDest { id: 6, min_level: 1, name: "The Town of Oren", x: 82323, y: 55466, z: -1480, fee: 500 },
    ClanHallTeleportDest { id: 7, min_level: 2, name: "Tower of Insolence", x: 114649, y: 11115, z: -5100, fee: 500 },
    ClanHallTeleportDest { id: 8, min_level: 2, name: "The Town of Giran", x: 83336, y: 147972, z: -3404, fee: 500 },
    ClanHallTeleportDest { id: 9, min_level: 2, name: "The Town of Aden", x: 146038, y: 30519, z: -2420, fee: 500 },
];

const PARTISAN_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Partisan Hideaway", x: 46467, y: 126885, z: -3720, fee: 500 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "Tanor Canyon", x: 43534, y: 164260, z: -2984, fee: 500 },
    ClanHallTeleportDest { id: 3, min_level: 1, name: "Cruma Marshlands", x: 5941, y: 125455, z: -3400, fee: 500 },
    ClanHallTeleportDest { id: 4, min_level: 1, name: "Execution Ground", x: 37566, y: 148224, z: -3699, fee: 500 },
    ClanHallTeleportDest { id: 5, min_level: 1, name: "The Town of Dion", x: 15472, y: 142880, z: -2699, fee: 500 },
    ClanHallTeleportDest { id: 6, min_level: 1, name: "Floran Village", x: 17430, y: 170103, z: -3506, fee: 500 },
    ClanHallTeleportDest { id: 7, min_level: 2, name: "Cruma Tower", x: 16050, y: 114176, z: -3576, fee: 500 },
    ClanHallTeleportDest { id: 8, min_level: 2, name: "Death Pass", x: 69770, y: 126371, z: -3800, fee: 500 },
    ClanHallTeleportDest { id: 9, min_level: 2, name: "The Town of Gludio", x: -12787, y: 122779, z: -3114, fee: 500 },
    ClanHallTeleportDest { id: 10, min_level: 2, name: "The Town of Giran", x: 83336, y: 147972, z: -3404, fee: 500 },
];

const DEVASTATED_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Blazing Swamp", x: 138879, y: -1860, z: -4050, fee: 500 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "The Cemetery", x: 166612, y: 20436, z: -3300, fee: 500 },
    ClanHallTeleportDest { id: 3, min_level: 1, name: "The Giants Cave", x: 181737, y: 46469, z: -4276, fee: 500 },
    ClanHallTeleportDest { id: 4, min_level: 1, name: "The Forest Of Mirrors", x: 148279, y: 72360, z: -3300, fee: 500 },
    ClanHallTeleportDest { id: 5, min_level: 1, name: "Town Of Aden", x: 144635, y: 26664, z: -2220, fee: 500 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "The Forbidden Gateway", x: 187561, y: 20490, z: -3550, fee: 500 },
    ClanHallTeleportDest { id: 7, min_level: 2, name: "Tower Of Insolence: 1st Floor", x: 114649, y: 11115, z: -5100, fee: 500 },
    ClanHallTeleportDest { id: 8, min_level: 2, name: "Hunters Village", x: 117304, y: 76318, z: -2670, fee: 500 },
];

/// Returns canonical C4 Clan Hall teleport destinations unlocked at `active_level` for `town`.
pub fn clan_hall_teleport_destinations(town: &str, active_level: i64) -> Vec<ClanHallTeleportDest> {
    if active_level <= 0 {
        return Vec::new();
    }
    let table: &[ClanHallTeleportDest] = match town {
        "Gludio" => GLUDIO_TELEPORTS,
        "Gludin" => GLUDIN_TELEPORTS,
        "Dion" => DION_TELEPORTS,
        "Giran" => GIRAN_TELEPORTS,
        "Aden" => ADEN_TELEPORTS,
        "Goddard" => GODDARD_TELEPORTS,
        "Bandits' Stronghold" => BANDITS_TELEPORTS,
        "Partisan's Hideaway" => PARTISAN_TELEPORTS,
        "Devastated Castle" => DEVASTATED_TELEPORTS,
        _ => return Vec::new(),
    };
    table
        .iter()
        .copied()
        .filter(|d| d.min_level <= active_level)
        .collect()
}

/// Validates a Clan Hall teleport destination request in canonical C4 gate order.
pub fn evaluate_clan_hall_teleport(
    owner_clan: bool,
    service_active: bool,
    teleport_level: i64,
    town: &str,
    dest_id: u32,
) -> Result<ClanHallTeleportDest, &'static str> {
    if !owner_clan {
        return Err("not_authorized");
    }
    if !service_active {
        return Err("service_not_due");
    }
    if teleport_level <= 0 {
        return Err("invalid_function");
    }
    clan_hall_teleport_destinations(town, teleport_level)
        .into_iter()
        .find(|d| d.id == dest_id)
        .ok_or("invalid_destination")
}

/// Canonical C4 Clan Hall item creation product entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanHallProduct {
    pub item_id: u32,
    pub min_level: i64,
    pub name: &'static str,
    pub price: i64,
}

const CLAN_HALL_PRODUCTS: &[ClanHallProduct] = &[
    // Stage 1: basic hall provisions.
    ClanHallProduct { item_id: 736, min_level: 1, name: "Scroll of Escape", price: 400 },
    ClanHallProduct { item_id: 1829, min_level: 1, name: "Scroll of Escape: Clan Hall", price: 500 },
    ClanHallProduct { item_id: 1061, min_level: 1, name: "Healing Potion", price: 330 },
    ClanHallProduct { item_id: 1831, min_level: 1, name: "Antidote", price: 75 },
    ClanHallProduct { item_id: 1833, min_level: 1, name: "Bandage", price: 75 },
    ClanHallProduct { item_id: 6316, min_level: 1, name: "Food for Wyvern", price: 300 },
    // Stage 2: advanced potions and scrolls.
    ClanHallProduct { item_id: 737, min_level: 2, name: "Scroll of Resurrection", price: 2000 },
    ClanHallProduct { item_id: 1539, min_level: 2, name: "Greater Healing Potion", price: 900 },
    ClanHallProduct { item_id: 1832, min_level: 2, name: "Greater Antidote", price: 180 },
    ClanHallProduct { item_id: 1834, min_level: 2, name: "Emergency Dressing", price: 180 },
    ClanHallProduct { item_id: 1374, min_level: 2, name: "Greater Haste Potion", price: 3000 },
    ClanHallProduct { item_id: 5591, min_level: 2, name: "CP Potion", price: 200 },
    // Stage 3: Grade 3 hall provisions.
    ClanHallProduct { item_id: 1375, min_level: 3, name: "Greater Swift Attack Potion", price: 6000 },
    ClanHallProduct { item_id: 6035, min_level: 3, name: "Magic Haste Potion", price: 2400 },
    ClanHallProduct { item_id: 6036, min_level: 3, name: "Greater Magic Haste Potion", price: 6000 },
    ClanHallProduct { item_id: 5592, min_level: 3, name: "Greater CP Potion", price: 500 },
    ClanHallProduct { item_id: 1540, min_level: 3, name: "Quick Healing Potion", price: 10000 },
    ClanHallProduct { item_id: 1538, min_level: 3, name: "Blessed Scroll of Escape", price: 150000 },
];

/// Returns canonical C4 Clan Hall item creation products unlocked at `active_level`.
pub fn clan_hall_products(active_level: i64) -> Vec<ClanHallProduct> {
    if active_level <= 0 {
        return Vec::new();
    }
    CLAN_HALL_PRODUCTS
        .iter()
        .copied()
        .filter(|p| p.min_level <= active_level)
        .collect()
}

/// Validates a Clan Hall item creation purchase and returns `(product, total_cost)`.
/// Enforces checked multiplication and the C4 `i32::MAX` Adena bound.
pub fn evaluate_clan_hall_item_purchase(
    owner_clan: bool,
    service_active: bool,
    item_level: i64,
    item_id: u32,
    qty: i64,
) -> Result<(ClanHallProduct, i64), &'static str> {
    if !owner_clan {
        return Err("not_authorized");
    }
    if !service_active {
        return Err("service_not_due");
    }
    if item_level <= 0 {
        return Err("invalid_function");
    }
    if qty <= 0 || qty > i64::from(i32::MAX) {
        return Err("invalid_quantity");
    }
    let prod = clan_hall_products(item_level)
        .into_iter()
        .find(|p| p.item_id == item_id)
        .ok_or("invalid_item")?;
    let total = prod
        .price
        .checked_mul(qty)
        .filter(|&c| c > 0 && c <= i64::from(i32::MAX))
        .ok_or("invalid_quantity")?;
    Ok((prod, total))
}

/// Returns whether `(x, y, z)` lies inside a Clan Hall's axis-aligned bounds
/// (or within a 1000-unit sphere around `spawn` when explicit bounds are absent).
#[inline]
pub fn clan_hall_contains_point(
    x: i32,
    y: i32,
    z: i32,
    spawn: (i32, i32, i32),
    bounds: Option<(i32, i32, i32, i32, i32, i32)>,
) -> bool {
    match bounds {
        Some((min_x, max_x, min_y, max_y, min_z, max_z)) => {
            x >= min_x && x <= max_x && y >= min_y && y <= max_y && z >= min_z && z <= max_z
        }
        None => {
            let dx = i64::from(x) - i64::from(spawn.0);
            let dy = i64::from(y) - i64::from(spawn.1);
            let dz = i64::from(z) - i64::from(spawn.2);
            dx * dx + dy * dy + dz * dz <= 1000 * 1000
        }
    }
}

/// Returns whether the caller may banish outsiders from an owned Clan Hall.
#[inline]
pub fn clan_hall_can_banish(owner_clan: bool, is_leader: bool) -> bool {
    owner_clan && is_leader
}

/// Returns whether a player with `player_clan_id` standing at `(x, y, z)` must be
/// ejected from a Clan Hall owned by `owner_clan_id`.
#[inline]
pub fn clan_hall_should_banish(
    owner_clan_id: i64,
    player_clan_id: i64,
    x: i32,
    y: i32,
    z: i32,
    spawn: (i32, i32, i32),
    bounds: Option<(i32, i32, i32, i32, i32, i32)>,
) -> bool {
    if owner_clan_id <= 0 || player_clan_id == owner_clan_id {
        return false;
    }
    clan_hall_contains_point(x, y, z, spawn, bounds)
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

    #[test]
    fn clan_hall_teleport_item_and_banish_match_c4() {
        assert_eq!(clan_hall_function_fee("hp", 240), Some(3750));
        assert_eq!(clan_hall_function_fee("mp", 25), Some(12000));
        assert_eq!(clan_hall_function_fee("support", 3), Some(5000));
        assert_eq!(clan_hall_function_fee("teleport", 1), Some(7000));
        assert_eq!(clan_hall_function_fee("teleport", 2), Some(14000));
        assert_eq!(clan_hall_function_fee("item", 1), Some(3000));
        assert_eq!(clan_hall_function_fee("item", 2), Some(7000));
        assert_eq!(clan_hall_function_fee("item", 3), Some(14000));
        assert_eq!(clan_hall_grade_levels(2, "item"), &[1, 2]);
        assert_eq!(clan_hall_grade_levels(3, "item"), &[1, 2, 3]);
        assert_eq!(
            evaluate_clan_hall_function_set(true, true, true, true, 2, "item", 3).error,
            Some("invalid_function")
        );
        assert!(evaluate_clan_hall_function_set(true, true, true, true, 3, "item", 3).ok);
        assert!(evaluate_clan_hall_function_set(true, true, true, true, 2, "teleport", 2).ok);

        assert!(clan_hall_teleport_destinations("Gludio", 0).is_empty());
        assert_eq!(clan_hall_teleport_destinations("Gludio", 1).len(), 5);
        assert_eq!(clan_hall_teleport_destinations("Gludio", 2).len(), 20);
        assert_eq!(clan_hall_teleport_destinations("Gludin", 2).len(), 20);
        assert_eq!(clan_hall_teleport_destinations("Dion", 2).len(), 14);
        assert_eq!(clan_hall_teleport_destinations("Giran", 2).len(), 11);
        assert_eq!(clan_hall_teleport_destinations("Aden", 2).len(), 24);
        assert_eq!(clan_hall_teleport_destinations("Goddard", 2).len(), 13);
        assert_eq!(clan_hall_teleport_destinations("Bandits' Stronghold", 1).len(), 6);
        assert_eq!(clan_hall_teleport_destinations("Bandits' Stronghold", 2).len(), 9);
        assert_eq!(clan_hall_teleport_destinations("Partisan's Hideaway", 1).len(), 6);
        assert_eq!(clan_hall_teleport_destinations("Partisan's Hideaway", 2).len(), 10);
        assert_eq!(clan_hall_teleport_destinations("Devastated Castle", 1).len(), 5);
        assert_eq!(clan_hall_teleport_destinations("Devastated Castle", 2).len(), 8);
        assert!(clan_hall_teleport_destinations("UnknownTown", 2).is_empty());
        assert_eq!(
            evaluate_clan_hall_teleport(false, true, 2, "Gludio", 1),
            Err("not_authorized")
        );
        assert_eq!(
            evaluate_clan_hall_teleport(true, false, 2, "Gludio", 1),
            Err("service_not_due")
        );
        assert_eq!(
            evaluate_clan_hall_teleport(true, true, 0, "Gludio", 1),
            Err("invalid_function")
        );
        assert_eq!(
            evaluate_clan_hall_teleport(true, true, 1, "Gludio", 9),
            Err("invalid_destination")
        );
        let dest = evaluate_clan_hall_teleport(true, true, 2, "Gludio", 9).unwrap();
        assert_eq!((dest.x, dest.y, dest.z, dest.fee), (-41055, 122647, -2889, 500));

        assert_eq!(CLAN_HALL_DECOS.len(), 65);
        let mut seen_ids = std::collections::HashSet::new();
        let mut seen_names = std::collections::HashSet::new();
        for d in CLAN_HALL_DECOS {
            assert!(seen_ids.insert(d.id), "duplicate deco id {}", d.id);
            assert!(seen_names.insert(d.name), "duplicate deco name {}", d.name);
            assert!(d.depth > 0 && d.period_days > 0 && d.fee > 0, "invalid deco {:?}", d);
        }
        // Monotonic multiplier and single-day fee across fireplace/rug/chandelier tiers.
        for (kind, range) in [
            (ClanHallDecoKind::HpRegen, 1_u32..=20),
            (ClanHallDecoKind::MpRegen, 21_u32..=30),
            (ClanHallDecoKind::ExpRestore, 33_u32..=44),
        ] {
            let mut prev_mult = 0;
            let mut prev_daily_fee = 0;
            for id in range {
                let d = clan_hall_deco_by_id(id).unwrap();
                assert_eq!(d.kind, kind);
                assert!(d.multiplier_pct > prev_mult, "non-monotonic mult on {:?}", d);
                prev_mult = d.multiplier_pct;
                if d.period_days == 1 {
                    assert!(d.fee > prev_daily_fee, "non-monotonic 1d fee on {:?}", d);
                    prev_daily_fee = d.fee;
                }
            }
        }
        let fp1 = clan_hall_deco_by_id(1).unwrap();
        assert_eq!((fp1.name, fp1.kind, fp1.multiplier_pct, fp1.period_days, fp1.fee), ("fireplace_12", ClanHallDecoKind::HpRegen, 120, 1, 700));
        let rug10 = clan_hall_deco_by_name("rug_150").unwrap();
        assert_eq!((rug10.id, rug10.kind, rug10.multiplier_pct, rug10.period_days, rug10.fee), (30, ClanHallDecoKind::MpRegen, 150, 2, 55000));
        let sh2 = clan_hall_deco_by_id(75).unwrap();
        assert_eq!((sh2.name, sh2.kind, sh2.multiplier_pct, sh2.period_days, sh2.fee), ("steward_hpregen_2", ClanHallDecoKind::HpRegen, 500, 7, 20000));
        assert_eq!(clan_hall_deco_for_function("hp", 180).unwrap().name, "fireplace_28");
        assert_eq!(clan_hall_deco_for_function("mp", 30).unwrap().name, "rug_130");
        assert_eq!(clan_hall_deco_for_function("exp", 50).unwrap().name, "chandelier_50");
        assert_eq!(clan_hall_deco_for_function("teleport", 1).unwrap().name, "mirror_1");
        assert_eq!(clan_hall_deco_for_function("teleport", 2).unwrap().name, "mirror_2");
        assert_eq!(clan_hall_deco_for_function("support", 8).unwrap().name, "bunting_8");
        assert!(clan_hall_deco_for_function("hp", 0).is_none());
        assert!(clan_hall_deco_by_id(999).is_none());
        // Advance billing specs honor canonical 1/2/3/7-day cycles.
        assert_eq!(clan_hall_function_billing_spec("hp", 20), Some((700, 1)));
        assert_eq!(clan_hall_function_billing_spec("hp", 100), Some((3500, 3)));
        assert_eq!(clan_hall_function_billing_spec("hp", 200), Some((7500, 3)));
        assert_eq!(clan_hall_function_billing_spec("mp", 10), Some((7500, 2)));
        assert_eq!(clan_hall_function_billing_spec("mp", 30), Some((27500, 2)));
        assert_eq!(clan_hall_function_billing_spec("exp", 20), Some((35000, 3)));
        assert_eq!(clan_hall_function_billing_spec("exp", 40), Some((70000, 3)));
        assert_eq!(clan_hall_function_billing_spec("teleport", 1), Some((7000, 7)));
        assert_eq!(clan_hall_function_billing_spec("teleport", 2), Some((6000, 3)));
        assert_eq!(clan_hall_function_billing_spec("item", 1), Some((3000, 1)));
        assert_eq!(clan_hall_function_billing_spec("hp", 0), None);
        assert_eq!(clan_hall_function_billing_spec("unknown", 1), None);
        assert_eq!(clan_hall_function_due_sec(1000, 3), 1000 + 3 * CLAN_HALL_DAY_SEC);
        assert_eq!(clan_hall_function_due_sec(1000, 0), 1000 + CLAN_HALL_DAY_SEC);
        assert_eq!(evaluate_clan_hall_function_advance_charge(700, 700), (true, 0));
        assert_eq!(evaluate_clan_hall_function_advance_charge(699, 700), (false, 699));
        assert_eq!(evaluate_clan_hall_function_advance_charge(1000, -1), (false, 1000));
        // Every allowed grade level resolves to a valid billing spec.
        for g in [1_i64, 2, 3, 31, 32, 33] {
            for kind in ["hp", "mp", "exp", "support", "teleport", "item"] {
                for &lvl in clan_hall_grade_levels(g, kind) {
                    assert!(
                        clan_hall_function_billing_spec(kind, lvl).is_some(),
                        "missing billing spec for grade={g} kind={kind} lvl={lvl}"
                    );
                }
            }
        }
        // Contestable hall residence grades (31, 32, 33) support tier-3 function levels.
        for g in [31_i64, 32, 33] {
            assert_eq!(clan_hall_grade_levels(g, "teleport"), &[1, 2]);
            assert_eq!(clan_hall_grade_levels(g, "item"), &[1, 2, 3]);
            assert!(evaluate_clan_hall_function_set(true, true, true, true, g, "hp", 180).ok);
        }

        assert!(clan_hall_products(0).is_empty());
        assert_eq!(clan_hall_products(1).len(), 6);
        assert_eq!(clan_hall_products(2).len(), 12);
        assert_eq!(clan_hall_products(3).len(), 18);
        assert_eq!(
            evaluate_clan_hall_item_purchase(false, true, 1, 736, 1),
            Err("not_authorized")
        );
        assert_eq!(
            evaluate_clan_hall_item_purchase(true, false, 1, 736, 1),
            Err("service_not_due")
        );
        assert_eq!(
            evaluate_clan_hall_item_purchase(true, true, 0, 736, 1),
            Err("invalid_function")
        );
        assert_eq!(
            evaluate_clan_hall_item_purchase(true, true, 1, 736, 0),
            Err("invalid_quantity")
        );
        assert_eq!(
            evaluate_clan_hall_item_purchase(true, true, 1, 1374, 1),
            Err("invalid_item")
        );
        assert_eq!(
            evaluate_clan_hall_item_purchase(true, true, 3, 1538, 20_000),
            Err("invalid_quantity")
        );
        let (prod, total) = evaluate_clan_hall_item_purchase(true, true, 1, 736, 3).unwrap();
        assert_eq!((prod.item_id, total), (736, 1200));

        let bounds = Some((-16400, -15551, 123275, 123850, -3200, -3000));
        let spawn = (-15975, 123562, -3101);
        assert!(clan_hall_can_banish(true, true));
        assert!(!clan_hall_can_banish(true, false));
        assert!(!clan_hall_can_banish(false, true));
        assert!(!clan_hall_should_banish(0, 5, spawn.0, spawn.1, spawn.2, spawn, bounds));
        assert!(!clan_hall_should_banish(10, 10, spawn.0, spawn.1, spawn.2, spawn, bounds));
        assert!(clan_hall_should_banish(10, 0, spawn.0, spawn.1, spawn.2, spawn, bounds));
        assert!(clan_hall_should_banish(10, 11, spawn.0, spawn.1, spawn.2, spawn, bounds));
        assert!(!clan_hall_should_banish(10, 11, -14393, 123671, -3112, spawn, bounds));
        assert!(clan_hall_should_banish(10, 11, spawn.0 + 999, spawn.1, spawn.2, spawn, None));
        assert!(!clan_hall_should_banish(10, 11, spawn.0 + 1001, spawn.1, spawn.2, spawn, None));

        // Clan hall door packet emission (`DoorInfo` 0x4c + `DoorStatusUpdate` 0x4d).
        assert_eq!(
            plan_clan_hall_door_packets(true, false, false),
            ClanHallDoorPacketPlan {
                send_door_info_0x4c: true,
                send_status_update_0x4d: true,
            }
        );
        assert_eq!(
            plan_clan_hall_door_packets(false, false, true),
            ClanHallDoorPacketPlan {
                send_door_info_0x4c: false,
                send_status_update_0x4d: true,
            }
        );
        assert_eq!(
            plan_clan_hall_door_packets(false, true, true),
            ClanHallDoorPacketPlan {
                send_door_info_0x4c: false,
                send_status_update_0x4d: false,
            }
        );
    }
}
