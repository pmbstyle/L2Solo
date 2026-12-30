//! Pure-safe C4 manor seed lookup, sowing/harvesting success chances, and crop yield.

use crate::manor_data::{ManorSeed, MANOR_SEEDS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HarvestItem {
    pub self_id: i32,
    pub amount: i32,
}

pub fn seed_by_id(seed_id: i32) -> Option<ManorSeed> {
    MANOR_SEEDS
        .binary_search_by_key(&seed_id, |s| s.seed_id)
        .ok()
        .map(|idx| MANOR_SEEDS[idx])
}

pub fn sow_success_chance(seed_id: i32, player_level: i32, target_level: i32) -> i32 {
    let Some(seed) = seed_by_id(seed_id) else {
        return 0;
    };
    let mut chance = if seed.alternative { 20 } else { 90 };
    // C4 patch notes: up to +/-5 levels from the seed level is free, then the
    // success chance drops by 5% for every further level of difference.
    if target_level < seed.level - 5 {
        chance -= 5 * ((seed.level - 5) - target_level);
    }
    if target_level > seed.level + 5 {
        chance -= 5 * (target_level - (seed.level + 5));
    }
    let diff = (player_level - target_level).abs();
    if diff > 5 {
        chance -= 5 * (diff - 5);
    }
    chance.max(1)
}

pub fn harvest_success_chance(player_level: i32, target_level: i32) -> i32 {
    let diff = (player_level - target_level).abs();
    let penalty = if diff > 5 { (diff - 5) * 5 } else { 0 };
    (100 - penalty).max(1)
}

pub fn strong_multiplier(skill_ids: &[i32]) -> i32 {
    let mut mult = 1;
    for &skill_id in skill_ids {
        // Strong Type skills: s_d2..s_dh map to 4303..=4311.
        if (4303..=4311).contains(&skill_id) {
            mult *= skill_id - 4301;
        }
    }
    mult
}

pub fn harvest_items(seed_id: i32, target_level: i32, skill_ids: &[i32]) -> Option<HarvestItem> {
    let seed = seed_by_id(seed_id)?;
    let mut count = strong_multiplier(skill_ids);
    let diff = target_level - (seed.level - 5);
    if diff > 0 {
        count += diff;
    }
    Some(HarvestItem {
        self_id: seed.crop_id,
        amount: count.max(1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_seeds_and_chances_and_strong_mob_yield() {
        assert_eq!(MANOR_SEEDS.len(), 190);
        assert_eq!(sow_success_chance(5016, 10, 10), 90);
        assert_eq!(sow_success_chance(5650, 10, 10), 20);
        // Seed-vs-target band is -5% per level outside the +/-5 band (not a flat -5).
        assert_eq!(sow_success_chance(5016, 10, 6), 90);
        assert_eq!(sow_success_chance(5016, 10, 5), 90);
        assert_eq!(sow_success_chance(5016, 4, 4), 85);
        assert_eq!(sow_success_chance(5016, 0, 0), 65);
        assert_eq!(sow_success_chance(5016, 20, 20), 65);
        assert_eq!(sow_success_chance(5016, 10, 20), 40);
        // Player-vs-target difference keeps its scaled -5%/level penalty.
        assert_eq!(sow_success_chance(5016, 20, 10), 65);
        assert_eq!(harvest_success_chance(10, 35), 1);
        assert_eq!(
            harvest_items(5650, 10, &[4305]),
            Some(HarvestItem {
                self_id: 5818,
                amount: 9
            })
        );
        assert_eq!(strong_multiplier(&[4303]), 2);
        assert_eq!(strong_multiplier(&[4303, 4304]), 6);
        assert_eq!(strong_multiplier(&[4311]), 10);
        assert_eq!(strong_multiplier(&[4305, 4311]), 40);
        assert_eq!(strong_multiplier(&[4312]), 1);
        let seed_6734 = seed_by_id(6734).expect("C4 Goddard Lv70 seed");
        assert_eq!(
            (seed_6734.level, seed_6734.crop_id, seed_6734.alternative),
            (70, 6549, true)
        );
        assert_eq!((seed_6734.seed_limit, seed_6734.crop_limit), (439, 167));
        let seed_5016 = seed_by_id(5016).expect("C4 Gludio Lv10 seed");
        assert_eq!((seed_5016.seed_limit, seed_5016.crop_limit), (8100, 9000));
        // Extra pre-cutover non-C4 seeds are not part of the C4 manor catalog.
        assert!(seed_by_id(5045).is_none());
        assert!(seed_by_id(5679).is_none());
        // Negative controls for unknown seed ID
        assert!(seed_by_id(999_999).is_none());
        assert_eq!(sow_success_chance(999_999, 10, 10), 0);
        assert!(harvest_items(999_999, 10, &[]).is_none());
    }

    #[test]
    fn manor_trade_tick_reserve_settlement_window_and_turnover_match_c4() {
        let seed_ok = evaluate_manor_trade(&ManorTradeInput {
            is_crop: false,
            amount: 10,
            quantity: 10,
            price: 100,
            reward_type: 0,
            max_adena: 2_147_483_647,
            treasury: 500,
            cross_territory: false,
            reward_item_price: 0,
        });
        assert!(seed_ok.ok && seed_ok.cost == 1000 && seed_ok.treasury_after == 1500);

        let seed_over_i32 = evaluate_manor_trade(&ManorTradeInput {
            is_crop: false,
            amount: 65_536,
            quantity: 65_536,
            price: 32_768,
            reward_type: 0,
            max_adena: 2_147_483_648,
            treasury: 500,
            cross_territory: false,
            reward_item_price: 0,
        });
        assert!(
            !seed_over_i32.ok
                && seed_over_i32.cost == 2_147_483_648
                && seed_over_i32.treasury_delta == 0
                && seed_over_i32.treasury_after == 500
        );
        let seed_at_i32 = evaluate_manor_trade(&ManorTradeInput {
            is_crop: false,
            amount: 2_147_483_647,
            quantity: 2_147_483_647,
            price: 1,
            reward_type: 0,
            max_adena: 2_147_483_648,
            treasury: 500,
            cross_territory: false,
            reward_item_price: 0,
        });
        assert!(
            seed_at_i32.ok
                && seed_at_i32.cost == 2_147_483_647
                && seed_at_i32.treasury_delta == 2_147_483_647
                && seed_at_i32.treasury_after == 2_147_484_147
        );

        let crop_fee = evaluate_manor_trade(&ManorTradeInput {
            is_crop: true,
            amount: 1,
            quantity: 1,
            price: 101,
            reward_type: 1,
            max_adena: 2_147_483_647,
            treasury: 1000,
            cross_territory: true,
            reward_item_price: 101,
        });
        // Cross-territory 5% commission is charged to the seller, not the castle treasury.
        assert!(
            crop_fee.ok
                && crop_fee.commission == 5
                && crop_fee.treasury_delta == -101
                && crop_fee.treasury_after == 899
        );
        // Exact treasury == cost succeeds even when cost + commission > treasury.
        let exact_treasury = evaluate_manor_trade(&ManorTradeInput {
            is_crop: true,
            amount: 10,
            quantity: 10,
            price: 100,
            reward_type: 1,
            max_adena: 2_147_483_647,
            treasury: 1000,
            cross_territory: true,
            reward_item_price: 100,
        });
        assert!(
            exact_treasury.ok
                && exact_treasury.commission == 50
                && exact_treasury.treasury_delta == -1000
                && exact_treasury.treasury_after == 0
        );
        // Negative control: treasury < cost rejects cleanly.
        let short_cost = evaluate_manor_trade(&ManorTradeInput {
            is_crop: true,
            amount: 10,
            quantity: 10,
            price: 100,
            reward_type: 1,
            max_adena: 2_147_483_647,
            treasury: 999,
            cross_territory: true,
            reward_item_price: 100,
        });
        assert!(
            !short_cost.ok
                && short_cost.commission == 50
                && short_cost.treasury_delta == 0
                && short_cost.treasury_after == 999
        );

        assert_eq!(evaluate_manor_tick(1000, 1001, 10), (false, false, true));
        assert_eq!(evaluate_manor_tick(1001, 1001, 0), (false, true, false));
        assert_eq!(evaluate_manor_reserve(1000, 100, 200), (true, Some(700), Some(300)));
        assert_eq!(evaluate_manor_reserve(100, 100, 1), (false, None, None));
        assert_eq!(evaluate_manor_reserve(i64::MAX, i64::MAX, 1), (false, None, None));
        assert_eq!(evaluate_manor_settlement(500, 1000, 600, 100), (900, 90, 10, 400, 0));
        let (_, tr_big, ret_big, _, _) = evaluate_manor_settlement(0, 0, 0, i64::MAX);
        assert!(tr_big > ret_big && tr_big + ret_big == i64::MAX);
        assert!(manor_configure_allowed_at(72_000_000, true, 10, 100, 1, 9000));
        assert!(!manor_configure_allowed_at(72_000_000, true, 10, 100, 3, 9000));
        assert!(!manor_configure_allowed_at(72_000_000, true, 9001, 100, 1, 9000));
        assert!(!manor_configure_allowed_at(71_940_000, true, 10, 100, 1, 9000));
        assert!(is_manor_config_window_open(72_000_000));
        assert!(!is_manor_config_window_open(71_940_000));
        assert!(is_manor_config_window_open(21_540_000));
        assert!(!is_manor_config_window_open(21_600_000));
        assert_eq!(evaluate_manor_turnover(72_001_000, 86_400_000, 72_300_000), (-86_400_000, 0));
        assert_eq!(evaluate_manor_turnover(72_300_000, 86_400_000, 72_300_000), (0, 86_400_000));
        assert_eq!(evaluate_manor_settlement(1000, 0, 0, 1).1, 1);
        assert_eq!(evaluate_manor_settlement(1000, 0, 0, 1).2, 0);
        assert_eq!(evaluate_manor_settlement(1000, 0, 0, 2).1, 1);
        assert_eq!(evaluate_manor_settlement(1000, 0, 0, 0).1, 0);
        assert_eq!(evaluate_manor_settlement(1000, 0, 0, 101).1, 90);
        // 10-minute lockout windows: [19:55:00, 20:05:00) and [05:55:00, 06:05:00) UTC.
        assert!(!is_manor_lockout_window(71_699_999));
        assert!(is_manor_lockout_window(71_700_000));
        assert!(is_manor_lockout_window(72_000_000));
        assert!(is_manor_lockout_window(72_299_999));
        assert!(!is_manor_lockout_window(72_300_000));
        assert!(!is_manor_lockout_window(21_299_999));
        assert!(is_manor_lockout_window(21_300_000));
        assert!(is_manor_lockout_window(21_600_000));
        assert!(is_manor_lockout_window(21_899_999));
        assert!(!is_manor_lockout_window(21_900_000));
        assert_eq!(MANOR_MAX_AMOUNT, i32::MAX as i64);
        assert_eq!(manor_price_bounds(5), (3, 50));
        assert_eq!(manor_price_bounds(50), (30, 500));
        assert_eq!(manor_price_bounds(101), (61, 1010));
        assert!(manor_price_within_bounds(30, 50));
        assert!(manor_price_within_bounds(500, 50));
        assert!(!manor_price_within_bounds(29, 50));
        assert!(!manor_price_within_bounds(501, 50));
        assert!(!manor_price_within_bounds(0, 50));
        assert!(!manor_price_within_bounds(50, 0));
    }
}

pub const MANOR_MAX_AMOUNT: i64 = i32::MAX as i64;
pub const MANOR_MAX_PRICE: i64 = 1_000_000;
pub const MANOR_CROSS_TERRITORY_FEE_PCT: i64 = 5;
pub const MANOR_MATURE_TRANSFER_PCT: i64 = 90;
pub const MANOR_DAY_MS: i64 = 86_400_000;
pub const MANOR_WINDOW_START_MS: i64 = 72_000_000;
pub const MANOR_WINDOW_END_MS: i64 = 21_600_000;
/// 10-minute maintenance / transition lockout duration centered on `20:00` and `06:00` UTC
/// (`19:55:00..20:04:59` and `05:55:00..06:04:59`).
pub const MANOR_LOCKOUT_DURATION_MS: i64 = 10 * 60_000;
/// Half-width before the anchor timestamp (`5` minutes).
pub const MANOR_LOCKOUT_BEFORE_MS: i64 = 5 * 60_000;
/// C4 minimum manor price multiplier in percent (`0.6x`).
pub const MANOR_PRICE_MIN_PCT: i64 = 60;
/// C4 maximum manor price multiplier (`10x`).
pub const MANOR_PRICE_MAX_MUL: i64 = 10;

/// Returns whether `now_ms` falls inside a 10-minute manor lockout window
/// (`[19:55, 20:05)` or `[05:55, 06:05)` UTC).
#[inline]
pub fn is_manor_lockout_window(now_ms: i64) -> bool {
    let tod = now_ms.rem_euclid(MANOR_DAY_MS);
    let after_ms = MANOR_LOCKOUT_DURATION_MS - MANOR_LOCKOUT_BEFORE_MS;
    (tod >= MANOR_WINDOW_START_MS - MANOR_LOCKOUT_BEFORE_MS
        && tod < MANOR_WINDOW_START_MS + after_ms)
        || (tod >= MANOR_WINDOW_END_MS - MANOR_LOCKOUT_BEFORE_MS
            && tod < MANOR_WINDOW_END_MS + after_ms)
}

/// Returns `(min_price, max_price)` enforcing C4 `0.6x..=10x` bounds around `base_price`
/// using exact integer arithmetic clamped to `1..=MANOR_MAX_PRICE`.
#[inline]
pub fn manor_price_bounds(base_price: i64) -> (i64, i64) {
    if base_price <= 0 {
        return (0, 0);
    }
    let b = i128::from(base_price);
    let min_p = ((b * i128::from(MANOR_PRICE_MIN_PCT) + 99) / 100)
        .clamp(1, i128::from(MANOR_MAX_PRICE)) as i64;
    let max_p = (b * i128::from(MANOR_PRICE_MAX_MUL))
        .clamp(i128::from(min_p), i128::from(MANOR_MAX_PRICE)) as i64;
    (min_p, max_p)
}

/// Whether `price` satisfies C4 `0.6x..=10x` bounds relative to `base_price`.
#[inline]
pub fn manor_price_within_bounds(price: i64, base_price: i64) -> bool {
    if price <= 0 || price > MANOR_MAX_PRICE || base_price <= 0 {
        return false;
    }
    let (min_p, max_p) = manor_price_bounds(base_price);
    price >= min_p && price <= max_p
}

/// Inputs for one manor seed buy or crop sell settlement (`manor.order_and_trade`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ManorTradeInput {
    pub is_crop: bool,
    pub amount: i64,
    pub quantity: i64,
    pub price: i64,
    pub reward_type: i64,
    pub max_adena: i64,
    pub treasury: i64,
    pub cross_territory: bool,
    pub reward_item_price: i64,
}

/// Outcome of one manor seed buy or crop sell settlement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManorTradeOutcome {
    pub ok: bool,
    pub cost: i64,
    pub reward_type: Option<&'static str>,
    pub reward_count: Option<i64>,
    pub treasury_delta: i64,
    pub commission: i64,
    pub treasury_after: i64,
}

/// Evaluates manor seed purchase or crop sale settlement rules.
#[inline]
pub fn evaluate_manor_trade(input: &ManorTradeInput) -> ManorTradeOutcome {
    let cost = input.amount.saturating_mul(input.price);
    let base_ok = input.amount > 0
        && input.amount <= MANOR_MAX_AMOUNT
        && input.price > 0
        && input.price <= MANOR_MAX_PRICE
        && input.amount <= input.quantity;
    if !input.is_crop {
        let ok = base_ok && cost <= i32::MAX as i64 && cost <= input.max_adena;
        let delta = if ok { cost } else { 0 };
        return ManorTradeOutcome {
            ok,
            cost,
            reward_type: None,
            reward_count: None,
            treasury_delta: delta,
            commission: 0,
            treasury_after: input.treasury.saturating_add(delta),
        };
    }
    let reward_type_valid = matches!(input.reward_type, 1 | 2);
    let reward_label = if input.reward_type == 2 {
        Some("secondary")
    } else {
        Some("primary")
    };
    let reward_count = if input.reward_item_price > 0 {
        cost / input.reward_item_price
    } else {
        0
    };
    let commission = if input.cross_territory && cost > 0 {
        ((i128::from(cost) * i128::from(MANOR_CROSS_TERRITORY_FEE_PCT)) / 100) as i64
    } else {
        0
    };
    // Cross-territory 5% commission is paid by the seller in Adena, not debited
    // from the castle treasury; the treasury only covers `cost`.
    let ok = base_ok
        && reward_type_valid
        && reward_count > 0
        && cost <= i32::MAX as i64
        && cost <= input.treasury;
    let delta = if ok { -cost } else { 0 };
    ManorTradeOutcome {
        ok,
        cost,
        reward_type: reward_label,
        reward_count: Some(reward_count),
        treasury_delta: delta,
        commission,
        treasury_after: input.treasury.saturating_add(delta),
    }
}

/// Evaluates manor order tick state: `(active, deleted, pending)`.
#[inline]
pub fn evaluate_manor_tick(now: i64, starts: i64, quantity: i64) -> (bool, bool, bool) {
    if now < starts {
        (false, false, true)
    } else if quantity <= 0 {
        (false, true, false)
    } else {
        (true, false, false)
    }
}

/// Reserves manor budget from castle treasury: `(ok, treasury_after, reserved)`.
#[inline]
pub fn evaluate_manor_reserve(
    treasury: i64,
    seed_cost: i64,
    crop_cost: i64,
) -> (bool, Option<i64>, Option<i64>) {
    if seed_cost < 0 || crop_cost < 0 {
        return (false, None, None);
    }
    let Some(reserved) = seed_cost.checked_add(crop_cost) else {
        return (false, None, None);
    };
    if reserved > treasury {
        (false, None, None)
    } else {
        (true, Some(treasury - reserved), Some(reserved))
    }
}

/// Settles end-of-cycle manor funds and mature harvest transfer (90% transferred).
/// Returns `(treasury_after, transferred, retained, refund, harvest_after)`.
#[inline]
pub fn evaluate_manor_settlement(
    treasury: i64,
    reserved: i64,
    spent: i64,
    mature_harvest: i64,
) -> (i64, i64, i64, i64, i64) {
    let refund = reserved.max(0).saturating_sub(spent.max(0)).max(0);
    let harvest = mature_harvest.max(0);
    let transferred = if harvest > 0 {
        (((harvest as i128) * (MANOR_MATURE_TRANSFER_PCT as i128)) / 100).max(1) as i64
    } else {
        0
    };
    let retained = harvest.saturating_sub(transferred);
    (
        treasury.saturating_add(refund),
        transferred,
        retained,
        refund,
        0,
    )
}

/// Whether the daily manor configuration window (`20:00..06:00`) is open.
#[inline]
pub fn is_manor_config_window_open(now_ms: i64) -> bool {
    let tod = now_ms.rem_euclid(MANOR_DAY_MS);
    tod >= MANOR_WINDOW_START_MS || tod < MANOR_WINDOW_END_MS
}

/// Whether configuring a manor seed/crop order is allowed at `now_ms`.
#[inline]
pub fn manor_configure_allowed_at(
    now_ms: i64,
    is_crop: bool,
    quantity: i64,
    price: i64,
    reward_type: i64,
    quota: i64,
) -> bool {
    let window_ok = is_manor_config_window_open(now_ms);
    let qty_ok = quantity >= 0 && quantity <= quota && quantity <= MANOR_MAX_AMOUNT;
    let price_ok = price > 0 && price <= MANOR_MAX_PRICE;
    let reward_ok = if is_crop {
        matches!(reward_type, 1 | 2)
    } else {
        true
    };
    window_ok && qty_ok && price_ok && reward_ok
}

/// Evaluates daily manor turnover offsets relative to `boundary_ms` (`20:05`).
#[inline]
pub fn evaluate_manor_turnover(now_ms: i64, day_ms: i64, boundary_ms: i64) -> (i64, i64) {
    if day_ms <= 0 {
        return (0, 0);
    }
    let tod = now_ms.rem_euclid(day_ms);
    if tod < boundary_ms {
        (-day_ms, 0)
    } else {
        (0, day_ms)
    }
}
