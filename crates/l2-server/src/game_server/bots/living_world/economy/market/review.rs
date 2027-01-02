//! BoardLook.review wakes on a new publication, a receipt, a material
//! undercut or a town visit. Keep the accepted price as the noise baseline
//! until a new price actually commits.
use super::*;
use super::{
    board::{self, Board},
    pricing::Roll,
};

use l2_bot_economy_core::{
    negotiation::LIMIT,
    price_belief::{self as belief, LineObservationInput, PriceMixtureInputs, StoreType},
};
use l2_bot_policy_core::price_decision::{Trader, trader_of};
use l2_bot_travel_core::persona_pk::understanding;
use serde::{Deserialize, Serialize};

const OWNERS: usize = 24;
const LINES: usize = 14;
const WRITES: usize = 8;
const BASIS: &str = "nativeLineBasis";

#[derive(Clone, Copy, Deserialize, Serialize)]
struct Basis {
    item: u32,
    count: i64,
    price: i64,
    deals: u64,
    fills: u64,
    rival: i64,
    sigma: f64,
    worth: f64,
}

struct Decision {
    line: i64,
    basis: Basis,
    change: Option<i64>, // zero withdraws the remainder
}

struct Look {
    idx: usize,
    shop: i64,
    revision: u64,
    lines: Vec<Decision>,
}

fn trader(b: &BotState) -> (Trader, f64) {
    let price = |key: &str, index| {
        b.extra_stats
            .get(key)
            .and_then(|v| v.get(index)?.as_f64())
            .filter(|n| n.is_finite() && *n >= 0.)
            .unwrap_or_default()
    };
    let hour = price("money", 0usize);
    let horizon = price("kitRates", 8);
    let (commitment, assertiveness, caution, knowledge) =
        b.persona.map_or((0.5, 0.5, 0.5, 0.3), |p| {
            (
                p.traits.commitment,
                p.traits.assertiveness,
                p.traits.caution,
                understanding(
                    p.drive,
                    p.traits.caution,
                    p.inclinations.speculation,
                    b.id as f64,
                ),
            )
        });
    (
        trader_of(
            hour,
            price("money", 1),
            horizon,
            commitment,
            assertiveness,
            caution,
            knowledge,
        ),
        hour,
    )
}

fn stock_price(id: u32, asked: f64, cost: f64, ceiling: f64, buyback: f64) -> f64 {
    if cost <= 0. {
        return asked;
    }
    let floor = cost.max(buyback + 1.);
    if !ceiling.is_finite() || ceiling <= 0. {
        return asked.max(floor);
    }
    if l2_bot_economy_core::merchant_stock::is_graded_shot(id) {
        return ceiling.max(floor);
    }
    asked.clamp(floor, ceiling.max(floor))
}

fn previous(b: &BotState, shop: &AfkBotShop, line: &AfkTradeLineRow) -> Option<Basis> {
    let raw = b.extra_stats.get(BASIS)?;
    if raw["shop"].as_i64() != Some(shop.shop_id) {
        return None;
    }
    let old: Basis = serde_json::from_value(raw["lines"].get(line.id.to_string())?.clone()).ok()?;
    (old.item == line.self_id
        && old.price == line.price
        && old.count >= line.count
        && old.sigma.is_finite()
        && old.worth.is_finite())
    .then_some(old)
}

fn fresh(b: &BotState, shop: &AfkBotShop) -> bool {
    b.extra_stats.get(BASIS).and_then(|m| m["shop"].as_i64()) != Some(shop.shop_id)
}

impl Look {
    fn read(
        l: &LivingWorld,
        world: &LoadedWorldData,
        idx: usize,
        book: &mut Board<'_>,
        now: i64,
    ) -> Self {
        let b = &l.bots[idx];
        let shop = board::store(b).expect("reviewed bot owns a store");
        let mut lines = Vec::with_capacity(shop.lines.len().min(LINES));
        let side = shop.store_type;
        let (t, hour) = trader(b);
        let visit = b
            .extra_stats
            .get("nativeLineVisit")
            .is_some_and(|v| v == true);
        for line in shop
            .lines
            .iter()
            .filter(|r| r.count > 0 && r.price > 0)
            .take(LINES)
        {
            let id = line.self_id;
            let current = line.price as f64;
            let fills = b
                .extra_stats
                .get("nativeLineFills")
                .and_then(|v| v.get(line.id.to_string())?.as_u64())
                .unwrap_or(u64::from(line.initial_count > line.count));
            let key = l.market_counters.classifier().classify(id);
            let deals = l.market_counters.read_counter(key, now as f64).deals;
            let rival = book.best(id, b.id, side, line.enchant);
            let price = |s| book.best(id, b.id, s, 0) as f64;
            let signals = l.market_counters.item_price_evidence_readonly(id);
            let mixture = belief::compute_mixture(PriceMixtureInputs {
                deals_log_median: signals.log_median,
                deals_count: signals.deals as f64,
                ask_price: price(1),
                bid_price: price(3),
                first_price: l.board.origins.prices.get(&id).copied(),
                counter_index: l.market_counters.index_of(key),
                demand_value: None,
            });
            let experience = l.board.knowledge(b, key) as f64;
            let prior = belief::prior_from_mixture(
                id,
                &mixture,
                Some(b.id),
                t.understanding,
                experience,
                !l.knowledge_disabled,
            );
            let mut basis = previous(b, shop, line).unwrap_or(Basis {
                item: id,
                count: line.initial_count.max(line.count),
                price: line.price,
                deals,
                fills: 0,
                rival,
                sigma: prior.map_or(0., |p| p.sigma()),
                worth: if side == 3 { current } else { 0. },
            });
            let stock = b
                .extra_stats
                .get("gnomeStock")
                .and_then(|v| v.get(id.to_string()))
                .filter(|_| line.enchant == 0);
            let cost = stock.and_then(|v| v["cost"].as_f64()).unwrap_or_default();
            let ceiling = stock
                .and_then(|v| v["ceiling"].as_f64())
                .unwrap_or(f64::INFINITY);
            let change = (|| {
                // Unavailable and reserved items leave the board before
                // evaluating price noise. The held remainder is returned.
                if !l.board.origins.sources.contains(&id) {
                    return Some(0);
                }
                if side == 1
                    && (b.reserved_bag(id) > b.spare(id)
                        || cost <= 0. && materials::pledged(&b.extra_stats, id))
                {
                    return Some(0);
                }
                let wire = world.item_wire.get(&id)?;
                let mut p = prior?;
                let obs = belief::line_observations(
                    &LineObservationInput {
                        store_type: StoreType::from_raw(side.into())?,
                        fills: fills as f64,
                        seen_fills: basis.fills as f64,
                        seen_counter: basis.deals as f64,
                        price: current,
                        counter_deals: deals as f64,
                        visit,
                    },
                    &p,
                );
                belief::learn(&mut p, &obs);
                let accepted = if basis.sigma > 0. {
                    basis.sigma
                } else {
                    p.sigma()
                };
                let moved = if rival > 0 && basis.rival > 0 {
                    (rival as f64 / basis.rival as f64).ln().abs() >= accepted
                } else {
                    (p.mu - (basis.price as f64).ln()).abs() >= accepted
                };
                let forced =
                    fills > basis.fills || basis.count != line.count || (side == 3 && visit);
                if side == 1 && !forced && !moved {
                    return None;
                }
                let mut own_units = 0i64;
                let mut joint = true;
                for row in shop
                    .lines
                    .iter()
                    .filter(|r| r.self_id == id && r.enchant == line.enchant && r.count > 0)
                {
                    own_units = own_units.saturating_add(row.count);
                    joint &= row.price == line.price;
                }
                let buyback = l2_bot_economy_core::price_anchor::npc_buy_price(wire.price);
                let (market, purchase_cap) = book.evaluate(board::Context {
                    b,
                    line,
                    side,
                    lot: l.market_counters.item_deals(id).units,
                    keep: cost,
                    buyback,
                    hour,
                    demand: &l.board.demand,
                    vendors: &l.suppliers.vendors,
                    now,
                    own_units,
                    joint,
                });
                let roll = Roll {
                    owner: b.id,
                    line: line.id,
                    item: id,
                    deals,
                    fills,
                };
                let mut worth = basis.worth;
                let chosen = if side == 3 {
                    // A new bid can spend the old escrow plus the available
                    // wallet. Other lines retain their own funds.
                    let money = b
                        .adena
                        .saturating_add(line.price.saturating_mul(line.count));
                    let cash = (money / line.count).min(LIMIT / line.count) as f64;
                    let value = l.suppliers.workshops.catalog.buy_line_price(
                        &l2_bot_economy_core::merchant_stock::MerchantStoreLineConfig {
                            self_id: id,
                            ..Default::default()
                        },
                    );
                    if value > 0. && value.is_finite() {
                        let cap = value.min(cash).floor();
                        if !forced
                            && !moved
                            && value.floor() == worth.floor()
                            && current <= cap.min(purchase_cap)
                        {
                            return None;
                        }
                        worth = value;
                        market
                            .bid(&p, t, roll, current, value, cap, purchase_cap)
                            .unwrap_or(0.)
                    } else {
                        let limit = purchase_cap.min(cash).floor();
                        if limit >= current {
                            return None;
                        }
                        limit
                    }
                } else {
                    let decision = market.ask(&p, t, roll, current);
                    let only = CRYSTAL_IDS.contains(&id) || cost > 0.;
                    let ask = if !decision.known || only && decision.npc {
                        if !only
                            || !decision.npc
                                && (market.truncated
                                    || market.history.is_some()
                                    || market.interest.is_some())
                        {
                            return None;
                        }
                        let quote = p.mu.exp().round();
                        if quote <= if decision.npc { 0. } else { buyback } {
                            return None;
                        }
                        quote
                    } else if decision.npc {
                        return Some(0);
                    } else {
                        decision.price
                    };
                    stock_price(id, ask, cost, ceiling, buyback)
                };
                if !chosen.is_finite() || chosen < 0. || chosen > (LIMIT / line.count) as f64 {
                    return None;
                }
                let unit = chosen.round() as i64;
                if unit == line.price {
                    return None;
                }
                basis = Basis {
                    item: id,
                    price: unit,
                    count: line.count,
                    deals,
                    fills,
                    rival,
                    sigma: p.sigma(),
                    worth,
                };
                Some(unit)
            })();
            lines.push(Decision {
                line: line.id,
                basis,
                change,
            });
        }
        Self {
            idx,
            shop: shop.shop_id,
            revision: shop.revision,
            lines,
        }
    }
}

mod commit;
#[cfg(test)]
mod tests;
