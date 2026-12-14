//! Pure-safe Rust numerical pricing kernels for L2Solo bot economy decisions
//! (`waitRate`, `traderOf`, `phi`, `saleUtility`, `purchaseCost`, `saleOutcome`,
//! `willingUnitsAt`, `cheaperAsks`, `exitCompetition`, `prepareAskGrid`,
//! `chooseAsk`, `chooseBid`, `chooseByValue`, `chooseByWeight`, `chooseSlots`).

use crate::{js_max, js_min};
use std::f64::consts::SQRT_2;

/// 19 prices from 2 widths under the centre to 2.5 over it.
pub const GRID: [f64; 19] = [
    -2.0, -1.75, -1.5, -1.25, -1.0, -0.75, -0.5, -0.25, 0.0, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75,
    2.0, 2.25, 2.5,
];
pub const NEAR_BEST: f64 = 0.02;
pub const PERCEPTION: f64 = 0.08;
pub const QUOTE_DEPTH: usize = 5;
pub const RIVALS_SEEN: usize = 20;
const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0;

#[inline]
pub fn is_safe_nonneg_int(v: f64) -> bool {
    v.is_finite() && v >= 0.0 && v <= MAX_SAFE_INT_F64 && v.fract() == 0.0
}

/// JS-exact `Math.round(x)` (half toward `+Infinity`, preserving `-0.0` for `[-0.5, 0)`).
#[inline]
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        let r = f + 1.0;
        if r == 0.0 && x < 0.0 {
            -0.0
        } else {
            r
        }
    } else {
        f
    }
}

#[inline]
pub fn wait_rate(hour_adena: f64, money_price: f64, gap_horizon_hours: f64) -> f64 {
    if gap_horizon_hours > 0.0 {
        let h = if hour_adena.is_nan() || hour_adena == 0.0 {
            0.0
        } else {
            js_max(0.0, hour_adena)
        };
        let m = if money_price.is_nan() || money_price == 0.0 {
            0.0
        } else {
            js_max(0.0, money_price)
        };
        h * m / gap_horizon_hours
    } else {
        0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trader {
    pub wait: f64,
    pub assertiveness: f64,
    pub caution: f64,
    pub understanding: f64,
}

#[inline]
pub fn trader_of(
    hour_adena: f64,
    money_price: f64,
    gap_horizon_hours: f64,
    commitment: f64,
    assertiveness: f64,
    caution: f64,
    understanding: f64,
) -> Trader {
    Trader {
        wait: wait_rate(hour_adena, money_price, gap_horizon_hours) * (1.5 - commitment),
        assertiveness,
        caution,
        understanding,
    }
}

/// Standard normal distribution function (Abramowitz and Stegun 7.1.26).
#[inline]
pub fn phi(z: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.3275911 * z.abs() / SQRT_2);
    let poly = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
        + 0.254829592)
        * t;
    let tail = poly * (-z * z / 2.0).exp();
    if z >= 0.0 {
        1.0 - tail / 2.0
    } else {
        tail / 2.0
    }
}

#[inline]
pub fn sale_utility(price: f64, reference: f64, caution: f64) -> f64 {
    if price >= reference {
        price
    } else {
        reference + (1.0 + caution) * (price - reference)
    }
}

#[inline]
pub fn purchase_cost(price: f64, reference: f64, caution: f64) -> f64 {
    if price <= reference {
        price
    } else {
        reference + (1.0 + caution) * (price - reference)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SaleOutcome {
    pub known: bool,
    pub sold: f64,
    pub residual: f64,
    pub receipts: f64,
    pub residual_value: f64,
}

impl SaleOutcome {
    #[inline]
    pub const fn unknown() -> Self {
        Self {
            known: false,
            sold: f64::NAN,
            residual: f64::NAN,
            receipts: f64::NAN,
            residual_value: f64::NAN,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn sale_outcome(
    units: f64,
    applicable_units: f64,
    willing_units: f64,
    cheaper_units: f64,
    price: f64,
    residual_unit_value: f64,
    delay_hours: f64,
    discount_rate: f64,
) -> SaleOutcome {
    if !is_safe_nonneg_int(units)
        || !is_safe_nonneg_int(cheaper_units)
        || !(applicable_units.is_finite() && applicable_units >= 0.0)
        || !(willing_units.is_finite() && willing_units >= 0.0)
        || !(price.is_finite() && price >= 0.0)
        || !(residual_unit_value.is_finite() && residual_unit_value >= 0.0)
        || !(delay_hours.is_finite() && delay_hours >= 0.0)
        || !(discount_rate.is_finite() && discount_rate >= 0.0)
    {
        return SaleOutcome::unknown();
    }
    let demand = js_max(0.0, js_min(applicable_units, willing_units) - cheaper_units);
    let sold = js_min(units, demand);
    let residual = units - sold;
    let receipts = sold * price * (-discount_rate * delay_hours).exp();
    let residual_value = residual * residual_unit_value;
    if receipts.is_finite() && residual_value.is_finite() {
        SaleOutcome {
            known: true,
            sold,
            residual,
            receipts,
            residual_value,
        }
    } else {
        SaleOutcome::unknown()
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn willing_units_at(
    mu: f64,
    width: f64,
    assertiveness: f64,
    price: f64,
    applicable_units: f64,
    landed: f64,
    npc_landed: f64,
    quoted_bid: bool,
) -> f64 {
    let centre = mu + (assertiveness - 0.5) * width;
    let wants = if quoted_bid {
        phi(assertiveness - 0.5)
    } else {
        1.0 - phi((price.ln() - centre) / width)
    };
    let chosen = if npc_landed.is_finite() {
        1.0 - phi((landed / npc_landed).ln() / PERCEPTION)
    } else {
        1.0
    };
    applicable_units * wants * chosen
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AskRow {
    pub owner_id: f64,
    pub enchant: f64,
    pub price: f64,
    pub count: f64,
}

pub fn cheaper_asks(asks: &[AskRow], owner_id: f64, price: f64, enchant: f64) -> (f64, bool) {
    let mut cheaper_units = 0.0;
    let limit = asks.len().min(QUOTE_DEPTH);
    for line in &asks[..limit] {
        if line.owner_id != owner_id && line.enchant == enchant && line.price < price {
            cheaper_units += line.count;
        }
    }
    let tail = asks.len() > QUOTE_DEPTH && asks[QUOTE_DEPTH].price < price;
    (cheaper_units, tail)
}

#[inline]
pub fn exit_competition(
    asks: &[AskRow],
    owner_id: f64,
    price: f64,
    enchant: f64,
    count: f64,
) -> (f64, bool) {
    let (cheaper_units, tail) = cheaper_asks(asks, owner_id, price, enchant);
    (cheaper_units, tail && cheaper_units < count)
}

#[inline]
pub fn near_floor(best: f64, base: f64) -> f64 {
    best - NEAR_BEST * (best - base).abs()
}

pub fn near_best_index(values: &[f64], base: f64, roll: f64) -> Option<usize> {
    if values.is_empty() {
        return None;
    }
    let mut best = f64::NEG_INFINITY;
    for &v in values {
        best = js_max(best, v);
    }
    let floor = near_floor(best, base);
    let mut near_indices = Vec::with_capacity(values.len());
    let mut total = 0.0_f64;
    for (idx, &v) in values.iter().enumerate() {
        if v >= floor {
            near_indices.push(idx);
            total += v - floor + 1e-9;
        }
    }
    if near_indices.is_empty() {
        return None;
    }
    let mut left = roll * total;
    for &idx in &near_indices {
        left -= values[idx] - floor + 1e-9;
        if left <= 0.0 {
            return Some(idx);
        }
    }
    near_indices.last().copied()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rival {
    pub landed: f64,
    pub units: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DemandSpec {
    pub source_idx: u32,
    pub applicable_units: f64,
    pub delay_hours: f64,
    pub conditional_units: Option<f64>,
    pub backed_units: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreparedDemand {
    pub source_idx: u32,
    pub applicable_units: f64,
    pub willing_units: f64,
    pub delay_hours: f64,
    pub net_demand: f64,
    pub discount: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AskGridEntry {
    pub price: f64,
    pub raw_utility: f64,
    pub demands: Vec<PreparedDemand>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreparedAskGrid {
    pub width: f64,
    pub reference: f64,
    pub npc_value: f64,
    pub keep: f64,
    pub keep_value: f64,
    pub known: bool,
    pub has_demand_meta: bool,
    pub entries: Vec<AskGridEntry>,
}

pub fn ask_grid_prices(mu: f64, width: f64, buyback: f64) -> Vec<f64> {
    let mut prices = Vec::with_capacity(GRID.len());
    let mut prev_price = -1.0_f64;
    for &g in &GRID {
        let price = js_max(1.0, js_round((mu + g * width).exp()));
        if price <= buyback || price == prev_price {
            continue;
        }
        prev_price = price;
        prices.push(price);
    }
    prices
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_ask_grid(
    mu: f64,
    width: f64,
    buyback: f64,
    keep_value_in: f64,
    own_trip: f64,
    npc_landed: f64,
    market_known: bool,
    applicable_units: f64,
    delay_hours: f64,
    truncated: bool,
    has_demand_meta: bool,
    trader_wait: f64,
    trader_assertiveness: f64,
    trader_caution: f64,
    rivals: &[Rival],
    per_price_demands: &[&[DemandSpec]],
    shared_demands: &[DemandSpec],
) -> PreparedAskGrid {
    let reference = mu.exp();
    let npc_value = sale_utility(buyback, reference, trader_caution);
    let keep = if keep_value_in > buyback {
        keep_value_in
    } else {
        buyback
    };
    let keep_value = if keep == buyback {
        npc_value
    } else {
        sale_utility(keep, reference, trader_caution)
    };
    let known = market_known
        && applicable_units.is_finite()
        && delay_hours.is_finite()
        && delay_hours >= 0.0
        && !truncated;
    let mut entries = Vec::new();
    if known
        && keep.is_finite()
        && keep >= 0.0
        && trader_wait.is_finite()
        && trader_wait >= 0.0
    {
        let prices = ask_grid_prices(mu, width, buyback);
        for (p_idx, &price) in prices.iter().enumerate() {
            let landed = price + own_trip;
            let mut ahead = 0.0_f64;
            for rival in rivals {
                if rival.landed < landed {
                    ahead += rival.units;
                }
            }
            if !is_safe_nonneg_int(ahead) {
                continue;
            }
            let raw_utility = sale_utility(price, reference, trader_caution);
            let specs = if per_price_demands.is_empty() {
                shared_demands
            } else if p_idx < per_price_demands.len() {
                per_price_demands[p_idx]
            } else {
                &[]
            };
            let mut prepared_demands = Vec::with_capacity(specs.len());
            for spec in specs {
                if !(spec.applicable_units.is_finite() && spec.applicable_units >= 0.0) {
                    continue;
                }
                let willing_units = match spec.conditional_units {
                    None => willing_units_at(
                        mu,
                        width,
                        trader_assertiveness,
                        price,
                        spec.applicable_units,
                        landed,
                        npc_landed,
                        false,
                    ),
                    Some(cond) => {
                        spec.backed_units
                            + willing_units_at(
                                mu,
                                width,
                                trader_assertiveness,
                                price,
                                cond,
                                landed,
                                npc_landed,
                                true,
                            )
                    }
                };
                if !(willing_units.is_finite() && willing_units >= 0.0)
                    || !(spec.delay_hours.is_finite() && spec.delay_hours >= 0.0)
                {
                    continue;
                }
                let net_demand =
                    js_max(0.0, js_min(spec.applicable_units, willing_units) - ahead);
                let discount = (-trader_wait * spec.delay_hours).exp();
                prepared_demands.push(PreparedDemand {
                    source_idx: spec.source_idx,
                    applicable_units: spec.applicable_units,
                    willing_units,
                    delay_hours: spec.delay_hours,
                    net_demand,
                    discount,
                });
            }
            if !prepared_demands.is_empty() {
                entries.push(AskGridEntry {
                    price,
                    raw_utility,
                    demands: prepared_demands,
                });
            }
        }
    }
    PreparedAskGrid {
        width,
        reference,
        npc_value,
        keep,
        keep_value,
        known,
        has_demand_meta,
        entries,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AskChoice {
    pub price: f64,
    pub value: f64,
    pub money: f64,
    pub sold: Option<f64>,
    pub residual: Option<f64>,
    pub npc: bool,
    pub npc_value: f64,
    pub known: bool,
    pub source_idx: Option<u32>,
    pub applicable_units: Option<f64>,
    pub willing_units: Option<f64>,
    pub delay_hours: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AskPlan {
    Done(AskChoice),
    NeedStanding {
        candidates: Vec<AskChoice>,
        best_value: f64,
        keep_value: f64,
    },
    Roll {
        candidates: Vec<AskChoice>,
        keep_value: f64,
    },
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_standing_ask(
    grid: &PreparedAskGrid,
    units: f64,
    current: f64,
    standing_specs: &[DemandSpec],
    rivals: &[Rival],
    own_trip: f64,
    npc_landed: f64,
    mu: f64,
    trader_wait: f64,
    trader_assertiveness: f64,
    trader_caution: f64,
    best_value: f64,
) -> Option<AskChoice> {
    let landed = current + own_trip;
    let mut ahead = 0.0_f64;
    for rival in rivals {
        if rival.landed < landed {
            ahead += rival.units;
        }
    }
    let mut standing: Option<AskChoice> = None;
    for spec in standing_specs {
        if !(spec.applicable_units.is_finite() && spec.applicable_units >= 0.0) {
            continue;
        }
        let willing_units = match spec.conditional_units {
            None => willing_units_at(
                mu,
                grid.width,
                trader_assertiveness,
                current,
                spec.applicable_units,
                landed,
                npc_landed,
                false,
            ),
            Some(cond) => {
                spec.backed_units
                    + willing_units_at(
                        mu,
                        grid.width,
                        trader_assertiveness,
                        current,
                        cond,
                        landed,
                        npc_landed,
                        true,
                    )
            }
        };
        if !(willing_units.is_finite() && willing_units >= 0.0) {
            continue;
        }
        let outcome = sale_outcome(
            units,
            spec.applicable_units,
            willing_units,
            ahead,
            current,
            grid.keep,
            spec.delay_hours,
            trader_wait,
        );
        if !outcome.known {
            continue;
        }
        let discount = (-trader_wait * spec.delay_hours).exp();
        let value = if units > 0.0 {
            (outcome.sold * sale_utility(current, grid.reference, trader_caution) * discount
                + outcome.residual * grid.keep_value)
                / units
        } else {
            0.0
        };
        let money = if units > 0.0 {
            (outcome.receipts + outcome.residual_value) / units
        } else {
            0.0
        };
        let cand = if grid.has_demand_meta {
            AskChoice {
                price: current,
                value,
                money,
                sold: Some(outcome.sold),
                residual: Some(outcome.residual),
                npc: false,
                npc_value: grid.npc_value,
                known: true,
                source_idx: Some(spec.source_idx),
                applicable_units: Some(spec.applicable_units),
                willing_units: Some(willing_units),
                delay_hours: Some(spec.delay_hours),
            }
        } else {
            AskChoice {
                price: current,
                value,
                money,
                sold: Some(outcome.sold),
                residual: Some(outcome.residual),
                npc: false,
                npc_value: grid.npc_value,
                known: true,
                source_idx: None,
                applicable_units: None,
                willing_units: None,
                delay_hours: None,
            }
        };
        if standing.as_ref().is_none_or(|s| cand.value > s.value) {
            standing = Some(cand);
        }
    }
    standing.filter(|s| s.value >= near_floor(best_value, grid.keep_value))
}

#[allow(clippy::too_many_arguments)]
pub fn choose_ask_plan(
    grid: &PreparedAskGrid,
    units: f64,
    buyback: f64,
    current: f64,
    standing_specs: Option<&[DemandSpec]>,
    rivals: &[Rival],
    own_trip: f64,
    npc_landed: f64,
    mu: f64,
    trader_wait: f64,
    trader_assertiveness: f64,
    trader_caution: f64,
) -> AskPlan {
    let valid_units = is_safe_nonneg_int(units);
    if !grid.known || !valid_units {
        return AskPlan::Done(if current > buyback {
            AskChoice {
                price: current,
                value: f64::NAN,
                money: f64::NAN,
                sold: None,
                residual: None,
                npc: false,
                npc_value: grid.npc_value,
                known: false,
                source_idx: None,
                applicable_units: None,
                willing_units: None,
                delay_hours: None,
            }
        } else {
            AskChoice {
                price: buyback,
                value: grid.npc_value,
                money: buyback,
                sold: None,
                residual: None,
                npc: true,
                npc_value: grid.npc_value,
                known: false,
                source_idx: None,
                applicable_units: None,
                willing_units: None,
                delay_hours: None,
            }
        });
    }

    let mut candidates = Vec::with_capacity(grid.entries.len());
    let mut best_value = f64::NEG_INFINITY;
    for entry in &grid.entries {
        let price = entry.price;
        let raw_utility = entry.raw_utility;
        let mut best: Option<AskChoice> = None;
        for demand in &entry.demands {
            let sold = js_min(units, demand.net_demand);
            let residual = units - sold;
            let receipts = sold * price * demand.discount;
            let residual_value = residual * grid.keep;
            if !receipts.is_finite() || !residual_value.is_finite() {
                continue;
            }
            let value = if units > 0.0 {
                (sold * raw_utility * demand.discount + residual * grid.keep_value) / units
            } else {
                0.0
            };
            if best.as_ref().is_none_or(|b| value > b.value) {
                let money = if units > 0.0 {
                    (receipts + residual_value) / units
                } else {
                    0.0
                };
                best = Some(if grid.has_demand_meta {
                    AskChoice {
                        price,
                        value,
                        money,
                        sold: Some(sold),
                        residual: Some(residual),
                        npc: false,
                        npc_value: grid.npc_value,
                        known: true,
                        source_idx: Some(demand.source_idx),
                        applicable_units: Some(demand.applicable_units),
                        willing_units: Some(demand.willing_units),
                        delay_hours: Some(demand.delay_hours),
                    }
                } else {
                    AskChoice {
                        price,
                        value,
                        money,
                        sold: Some(sold),
                        residual: Some(residual),
                        npc: false,
                        npc_value: grid.npc_value,
                        known: true,
                        source_idx: None,
                        applicable_units: None,
                        willing_units: None,
                        delay_hours: None,
                    }
                });
            }
        }
        if let Some(choice) = best {
            if choice.value > best_value {
                best_value = choice.value;
            }
            candidates.push(choice);
        }
    }

    if candidates.is_empty() || best_value <= grid.npc_value {
        return AskPlan::Done(AskChoice {
            price: buyback,
            value: grid.npc_value,
            money: buyback,
            sold: None,
            residual: None,
            npc: true,
            npc_value: grid.npc_value,
            known: true,
            source_idx: None,
            applicable_units: None,
            willing_units: None,
            delay_hours: None,
        });
    }

    if current > buyback {
        match standing_specs {
            None => {
                return AskPlan::NeedStanding {
                    candidates,
                    best_value,
                    keep_value: grid.keep_value,
                };
            }
            Some(specs) => {
                if let Some(s) = evaluate_standing_ask(
                    grid,
                    units,
                    current,
                    specs,
                    rivals,
                    own_trip,
                    npc_landed,
                    mu,
                    trader_wait,
                    trader_assertiveness,
                    trader_caution,
                    best_value,
                ) {
                    return AskPlan::Done(s);
                }
            }
        }
    }

    AskPlan::Roll {
        candidates,
        keep_value: grid.keep_value,
    }
}

pub fn finish_ask_roll(
    mut candidates: Vec<AskChoice>,
    keep_value: f64,
    roll: f64,
) -> Option<AskChoice> {
    if candidates.is_empty() {
        return None;
    }
    let values: Vec<f64> = candidates.iter().map(|c| c.value).collect();
    let idx = near_best_index(&values, keep_value, roll).unwrap_or(candidates.len() - 1);
    Some(candidates.swap_remove(idx))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BidChoice {
    pub price: f64,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BidPlan {
    None,
    Done(BidChoice),
    Roll(Vec<BidChoice>),
}

#[allow(clippy::too_many_arguments)]
pub fn choose_bid_plan(
    mu: f64,
    width: f64,
    assertiveness: f64,
    caution: f64,
    wait: f64,
    worth: f64,
    cap: f64,
    finite_purchase_cap: bool,
    units: f64,
    lot: f64,
    buyers_per_hour: f64,
    current: f64,
) -> BidPlan {
    let reference = mu.exp();
    let centre = mu - (assertiveness - 0.5) * width;
    let deals = (units / lot).ceil();
    let value_at = |price: f64| -> Option<BidChoice> {
        let accepts = phi((price.ln() - centre) / width);
        let gain = worth - purchase_cost(price, reference, caution);
        if !(gain > 0.0) || !(accepts > 0.0) {
            return None;
        }
        let rate = buyers_per_hour * accepts;
        let value = if rate > 0.0 {
            gain * (-wait * (deals + 1.0) / 2.0 / rate).exp()
        } else {
            gain * accepts
        };
        Some(BidChoice { price, value })
    };

    let mut candidates: Vec<BidChoice> = Vec::with_capacity(GRID.len() + 1);
    for &z in &GRID {
        let price = js_max(1.0, js_round((mu + z * width).exp()));
        if price > cap || candidates.iter().any(|c| c.price == price) {
            continue;
        }
        if let Some(cand) = value_at(price) {
            candidates.push(cand);
        }
    }

    if finite_purchase_cap && cap >= 1.0 {
        let floor_cap = cap.floor();
        if !candidates.iter().any(|c| c.price == floor_cap) {
            if let Some(cand) = value_at(floor_cap) {
                candidates.push(cand);
            }
        }
    }

    if candidates.is_empty() {
        return BidPlan::None;
    }

    let mut best_value = f64::NEG_INFINITY;
    for c in &candidates {
        best_value = js_max(best_value, c.value);
    }

    if current > 0.0 && current <= cap {
        if let Some(standing) = value_at(current) {
            if standing.value >= best_value - NEAR_BEST * best_value.abs() {
                return BidPlan::Done(standing);
            }
        }
    }

    BidPlan::Roll(candidates)
}

pub fn finish_bid_roll(candidates: &[BidChoice], roll: f64) -> Option<BidChoice> {
    let values: Vec<f64> = candidates.iter().map(|c| c.value).collect();
    near_best_index(&values, 0.0, roll).map(|idx| candidates[idx])
}

pub fn has_finite_value(values: &[f64]) -> bool {
    values.iter().any(|v| v.is_finite())
}

pub fn choose_by_value_index(values: &[f64], min_weight: f64, roll: f64) -> Option<usize> {
    let valid_indices: Vec<usize> = values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| if v.is_finite() { Some(i) } else { None })
        .collect();
    if valid_indices.is_empty() {
        return None;
    }
    let mut best = f64::NEG_INFINITY;
    for &idx in &valid_indices {
        best = js_max(best, values[idx]);
    }
    let floor = best - NEAR_BEST * best.abs();
    let mut near = 0.0_f64;
    for &idx in &valid_indices {
        let v = values[idx];
        if v >= floor {
            near += v - floor + 1e-9;
        }
    }
    let mut weights = Vec::with_capacity(valid_indices.len());
    let mut total = 0.0_f64;
    for &idx in &valid_indices {
        let v = values[idx];
        let w = if v >= floor {
            v - floor + 1e-9
        } else {
            min_weight * near
        };
        total += w;
        weights.push(w);
    }
    let mut left = roll * total;
    for (pos, &w) in weights.iter().enumerate() {
        left -= w;
        if left <= 0.0 {
            return Some(valid_indices[pos]);
        }
    }
    valid_indices.last().copied()
}

pub fn choose_by_weight_index(values: &[f64], min_weight: f64, roll: f64) -> Option<usize> {
    let valid_indices: Vec<usize> = values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| if v.is_finite() { Some(i) } else { None })
        .collect();
    if valid_indices.is_empty() {
        return None;
    }
    let mut positive = 0.0_f64;
    let mut worst = f64::INFINITY;
    for &idx in &valid_indices {
        let v = values[idx];
        positive += js_max(0.0, v);
        worst = js_min(worst, v);
    }
    let weight_of = |v: f64| -> f64 {
        if positive > 0.0 {
            js_max(0.0, v)
        } else {
            v - worst
        }
    };
    let mut total = 0.0_f64;
    for &idx in &valid_indices {
        total += weight_of(values[idx]);
    }
    let len_f = valid_indices.len() as f64;
    let floor = if total > 0.0 {
        min_weight * total / len_f
    } else {
        1.0
    };
    let mut left = roll * (total + floor * len_f);
    for &idx in &valid_indices {
        left -= weight_of(values[idx]) + floor;
        if left <= 0.0 {
            return Some(idx);
        }
    }
    valid_indices.last().copied()
}

struct SeededRng {
    h: u32,
}

impl SeededRng {
    fn new(seed: &str) -> Self {
        let mut h: u32 = 2166136261;
        let units: Vec<u16> = seed.encode_utf16().collect();
        let mut i = 0;
        while i < units.len() {
            let unit = units[i] as u32;
            h = (h ^ unit).wrapping_mul(16777619);
            if (0xD800..=0xDBFF).contains(&unit)
                && i + 1 < units.len()
                && (0xDC00..=0xDFFF).contains(&(units[i + 1] as u32))
            {
                i += 1;
            }
            i += 1;
        }
        Self { h }
    }

    fn next(&mut self) -> f64 {
        self.h = self.h.wrapping_add(0x6D2B79F5);
        let mut t = (self.h ^ (self.h >> 15)).wrapping_mul(1 | self.h);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
        (t ^ (t >> 14)) as f64 / 4_294_967_296.0
    }
}

pub fn choose_slots(weights: &[f64], slots: f64, seed: &str) -> Vec<u32> {
    let mut pool: Vec<(u32, f64)> = weights
        .iter()
        .enumerate()
        .filter_map(|(i, &w)| if w > 0.0 { Some((i as u32, w)) } else { None })
        .collect();
    let mut chosen = Vec::new();
    let mut rng = SeededRng::new(seed);
    while (chosen.len() as f64) < slots && !pool.is_empty() {
        let mut total = 0.0_f64;
        for &(_, w) in &pool {
            total += w;
        }
        let mut left = rng.next() * total;
        let mut at = 0;
        while at < pool.len() - 1 {
            left -= pool[at].1;
            if left <= 0.0 {
                break;
            }
            at += 1;
        }
        chosen.push(pool[at].0);
        pool.remove(at);
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_rate_and_trader_of() {
        assert_eq!(wait_rate(76797.0, 0.0, 0.0), 0.0);
        assert_eq!(wait_rate(76797.0, 3.235e-5, f64::NAN), 0.0);
        let r = wait_rate(76797.0, 3.235e-5, 59.1);
        assert!((r - 0.042).abs() < 0.002);

        let t0 = trader_of(10000.0, 0.001, 10.0, 0.0, 0.5, 0.5, 0.3);
        let t1 = trader_of(10000.0, 0.001, 10.0, 1.0, 0.5, 0.5, 0.3);
        assert!(t0.wait > 0.0);
        assert!(t0.wait > t1.wait);
    }

    #[test]
    fn phi_and_utility_parity() {
        assert!((phi(0.0) - 0.5).abs() < 1e-7);
        assert!(phi(-3.0) < 0.01 && phi(3.0) > 0.99);
        assert!(phi(f64::NAN).is_nan());
        assert_eq!(phi(f64::INFINITY), 1.0);
        assert_eq!(phi(f64::NEG_INFINITY), 0.0);

        assert_eq!(sale_utility(1200.0, 1000.0, 0.5), 1200.0);
        assert_eq!(sale_utility(800.0, 1000.0, 0.5), 700.0);
        assert_eq!(purchase_cost(800.0, 1000.0, 0.5), 800.0);
        assert_eq!(purchase_cost(1200.0, 1000.0, 0.5), 1300.0);
    }

    #[test]
    fn js_round_parity() {
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(js_round(0.5), 1.0);
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(-0.5).to_bits(), (-0.0_f64).to_bits());
        assert_eq!(js_round(-1.5), -1.0);
    }

    #[test]
    fn sale_outcome_and_willing() {
        let out = sale_outcome(100.0, 10.0, 8.0, 3.0, 100.0, 2.0, 0.0, 0.0);
        assert!(out.known);
        assert_eq!(out.sold, 5.0);
        assert_eq!(out.residual, 95.0);
        assert_eq!(out.receipts, 500.0);
        assert_eq!(out.residual_value, 190.0);

        assert!(!sale_outcome(1.5, 10.0, 10.0, 0.0, 100.0, 0.0, 0.0, 0.0).known);
        assert!(!sale_outcome(1.0, f64::NAN, 10.0, 0.0, 100.0, 0.0, 0.0, 0.0).known);

        let w = willing_units_at(
            1000.0_f64.ln(),
            0.6 / 11.0_f64.sqrt(),
            0.5,
            500.0,
            20.0,
            500.0,
            f64::INFINITY,
            true,
        );
        assert!((w - 20.0 * phi(0.0)).abs() < 1e-12);
    }

    #[test]
    fn cheaper_asks_and_competition() {
        let asks = [
            AskRow { owner_id: 20.0, enchant: 0.0, price: 300.0, count: 1.0 },
            AskRow { owner_id: 21.0, enchant: 0.0, price: 301.0, count: 1.0 },
            AskRow { owner_id: 22.0, enchant: 0.0, price: 302.0, count: 1.0 },
            AskRow { owner_id: 23.0, enchant: 0.0, price: 303.0, count: 1.0 },
            AskRow { owner_id: 24.0, enchant: 0.0, price: 304.0, count: 1.0 },
            AskRow { owner_id: 25.0, enchant: 0.0, price: 305.0, count: 1.0 },
        ];
        assert_eq!(cheaper_asks(&asks, 42.0, 500.0, 0.0), (5.0, true));
        assert_eq!(exit_competition(&asks, 42.0, 500.0, 0.0, 20.0), (5.0, true));
        assert_eq!(exit_competition(&asks, 42.0, 500.0, 0.0, 5.0), (5.0, false));
    }

    #[test]
    fn ask_grid_and_bid_selection() {
        let mu = 1000.0_f64.ln();
        let width = 0.6 / 11.0_f64.sqrt();
        let specs = [DemandSpec {
            source_idx: 0,
            applicable_units: 4.0,
            delay_hours: 0.25,
            conditional_units: None,
            backed_units: 0.0,
        }];
        let grid = prepare_ask_grid(
            mu,
            width,
            50.0,
            0.0,
            0.0,
            f64::INFINITY,
            true,
            4.0,
            0.25,
            false,
            false,
            0.042,
            0.5,
            0.5,
            &[],
            &[],
            &specs,
        );
        assert!(grid.known);
        assert!(!grid.entries.is_empty());

        let plan = choose_ask_plan(
            &grid,
            1.0,
            50.0,
            0.0,
            Some(&specs),
            &[],
            0.0,
            f64::INFINITY,
            mu,
            0.042,
            0.5,
            0.5,
        );
        match plan {
            AskPlan::Roll { candidates, keep_value } => {
                let picked = finish_ask_roll(candidates, keep_value, 0.5).unwrap();
                assert!(!picked.npc && picked.price > 50.0);
                // Standing price holds
                let stand = choose_ask_plan(
                    &grid,
                    1.0,
                    50.0,
                    picked.price,
                    Some(&specs),
                    &[],
                    0.0,
                    f64::INFINITY,
                    mu,
                    0.042,
                    0.5,
                    0.5,
                );
                assert!(matches!(stand, AskPlan::Done(c) if c.price == picked.price));
            }
            _ => panic!("expected Roll"),
        }

        // Bid capped below cost
        let bid_none = choose_bid_plan(
            mu,
            width,
            0.5,
            0.5,
            0.042,
            1000.0,
            100.0,
            false,
            1.0,
            1.0,
            4.0,
            0.0,
        );
        assert_eq!(bid_none, BidPlan::None);

        let bid_roll = choose_bid_plan(
            mu,
            width,
            0.5,
            0.5,
            0.042,
            1000.0,
            2000.0,
            false,
            1.0,
            1.0,
            4.0,
            0.0,
        );
        match bid_roll {
            BidPlan::Roll(cands) => {
                let picked = finish_bid_roll(&cands, 0.5).unwrap();
                assert!(picked.price < 1000.0);
            }
            _ => panic!("expected BidPlan::Roll"),
        }
    }

    #[test]
    fn value_weight_and_slots() {
        assert_eq!(choose_by_value_index(&[f64::NAN, f64::INFINITY], 0.02, 0.5), None);
        assert_eq!(choose_by_value_index(&[10.0, 100.0], 0.02, 0.0), Some(0));
        assert_eq!(choose_by_value_index(&[10.0, 100.0], 0.02, 0.99), Some(1));

        assert_eq!(choose_by_weight_index(&[-10.0, -2.0], 0.02, 0.5), Some(1));
        assert_eq!(choose_by_weight_index(&[f64::NAN], 0.02, 0.5), None);

        let picked = choose_slots(&[90.0, 10.0, 0.0], 5.0, "x");
        assert_eq!(picked.len(), 2);
        assert!(!picked.contains(&2));
    }
}
