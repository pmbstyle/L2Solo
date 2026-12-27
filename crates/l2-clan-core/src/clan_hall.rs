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
        (3, "hp") => &[80, 120, 180, 240, 300],
        (3, "mp") => &[5, 15, 30, 40],
        (3, "exp") => &[15, 25, 35, 50],
        (3, "support") => &[3, 5, 7, 8],
        (1 | 2 | 3, "teleport") => &[1, 2],
        (1 | 2, "item") => &[1, 2],
        (3, "item") => &[1, 2, 3],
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
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Gludio Town Square", x: -14393, y: 123671, z: -3112, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "Gludin Village", x: -80826, y: 149775, z: -3045, fee: 500 },
    ClanHallTeleportDest { id: 3, min_level: 2, name: "Ruins of Agony", x: -41248, y: 122848, z: -2904, fee: 500 },
    ClanHallTeleportDest { id: 4, min_level: 2, name: "Ruins of Despair", x: -19120, y: 136816, z: -3752, fee: 500 },
    ClanHallTeleportDest { id: 5, min_level: 2, name: "The Ant Nest", x: -9959, y: 176184, z: -4160, fee: 500 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Windawood Manor", x: -28327, y: 155125, z: -3496, fee: 500 },
];

const GLUDIN_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Gludin Village", x: -80826, y: 149775, z: -3045, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "Gludin Harbor", x: -89199, y: 149962, z: -3590, fee: 500 },
    ClanHallTeleportDest { id: 3, min_level: 2, name: "Abandoned Camp", x: -56742, y: 140569, z: -2630, fee: 500 },
    ClanHallTeleportDest { id: 4, min_level: 2, name: "Orc Barracks", x: -90562, y: 108182, z: -3553, fee: 500 },
    ClanHallTeleportDest { id: 5, min_level: 2, name: "Forgotten Temple", x: -53838, y: 179285, z: -4642, fee: 500 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Fellmere Lake", x: -66931, y: 120296, z: -3656, fee: 500 },
];

const DION_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Dion Town Square", x: 18643, y: 145420, z: -3152, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "Floran Village", x: 17835, y: 170271, z: -3509, fee: 500 },
    ClanHallTeleportDest { id: 3, min_level: 2, name: "Cruma Tower", x: 17225, y: 114173, z: -3440, fee: 500 },
    ClanHallTeleportDest { id: 4, min_level: 2, name: "Plains of Dion", x: 630, y: 179184, z: -3720, fee: 500 },
    ClanHallTeleportDest { id: 5, min_level: 2, name: "Bee Hive", x: 34475, y: 188095, z: -2976, fee: 500 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Execution Ground", x: 51055, y: 141959, z: -2870, fee: 500 },
];

const GIRAN_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Giran Town Square", x: 81925, y: 149104, z: -3495, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "Giran Harbor", x: 47114, y: 187152, z: -3487, fee: 500 },
    ClanHallTeleportDest { id: 3, min_level: 2, name: "Dragon Valley", x: 73024, y: 118485, z: -3688, fee: 500 },
    ClanHallTeleportDest { id: 4, min_level: 2, name: "Antharas' Lair", x: 131557, y: 114509, z: -3712, fee: 500 },
    ClanHallTeleportDest { id: 5, min_level: 2, name: "Devil's Isle", x: 43408, y: 206881, z: -3752, fee: 500 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Breka's Stronghold", x: 85546, y: 131328, z: -3672, fee: 500 },
];

const ADEN_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Aden Town Square", x: 147450, y: 28081, z: -2264, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "Coliseum", x: 150086, y: 46733, z: -3412, fee: 500 },
    ClanHallTeleportDest { id: 3, min_level: 2, name: "Enchanted Valley, Northern Region", x: 104426, y: 33746, z: -3800, fee: 500 },
    ClanHallTeleportDest { id: 4, min_level: 2, name: "Blazing Swamp", x: 159676, y: -13544, z: -2832, fee: 500 },
    ClanHallTeleportDest { id: 5, min_level: 2, name: "Forest of Mirrors", x: 142065, y: 81300, z: -3000, fee: 500 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Anghel Waterfall", x: 166182, y: 91560, z: -3160, fee: 500 },
];

const GODDARD_TELEPORTS: &[ClanHallTeleportDest] = &[
    ClanHallTeleportDest { id: 1, min_level: 1, name: "Goddard Town Square", x: 147699, y: -56530, z: -2807, fee: 0 },
    ClanHallTeleportDest { id: 2, min_level: 1, name: "Garden of Beasts", x: 139706, y: -54712, z: -3280, fee: 500 },
    ClanHallTeleportDest { id: 3, min_level: 2, name: "Varka Silenos Stronghold", x: 125740, y: -40864, z: -3726, fee: 500 },
    ClanHallTeleportDest { id: 4, min_level: 2, name: "Ketra Orc Outpost", x: 146990, y: -67128, z: -3640, fee: 500 },
    ClanHallTeleportDest { id: 5, min_level: 2, name: "Hot Springs", x: 144880, y: -113468, z: -2560, fee: 500 },
    ClanHallTeleportDest { id: 6, min_level: 2, name: "Wall of Argos", x: 165054, y: -47861, z: -3560, fee: 500 },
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
        assert_eq!(clan_hall_teleport_destinations("Gludio", 1).len(), 2);
        assert_eq!(clan_hall_teleport_destinations("Gludio", 2).len(), 6);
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
            evaluate_clan_hall_teleport(true, true, 1, "Gludio", 3),
            Err("invalid_destination")
        );
        let dest = evaluate_clan_hall_teleport(true, true, 2, "Gludio", 3).unwrap();
        assert_eq!((dest.x, dest.y, dest.z, dest.fee), (-41248, 122848, -2904, 500));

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
    }
}
