//! PriceDecision evaluates only observed demand. Past purchases and
//! public bids are alternative forecasts of the same possible buyers.
use l2_bot_economy_core::price_belief::{PriceBelief, tendency_roll};
use l2_bot_policy_core::price_decision::{
    self as price, AskChoice, AskPlan, BidPlan, DemandSpec, Rival, Trader,
};
use l2_trade_core::buy_interest::{DemandSnapshot, quantities};

#[derive(Clone, Copy)]
pub(super) struct Roll {
    pub owner: i64,
    pub line: i64,
    pub item: u32,
    pub deals: u64,
    pub fills: u64,
}
impl Roll {
    fn sample(self, side: &str) -> f64 {
        tendency_roll(&[
            Some(side),
            Some(&self.owner.to_string()),
            Some(&self.line.to_string()),
            Some(&self.item.to_string()),
            Some(&self.deals.to_string()),
            Some(&self.fills.to_string()),
        ])
    }
}

#[derive(Clone, Copy)]
pub(super) struct History {
    pub units: f64,
    pub delay: f64,
    pub arrivals: f64,
}

pub(super) struct Market {
    pub history: Option<History>,
    pub interest: Option<DemandSnapshot>,
    pub lot: f64,
    pub units: f64,
    pub rivals: Vec<Rival>,
    pub npc_landed: f64,
    pub own_trip: f64,
    pub buyback: f64,
    pub keep: f64,
    pub truncated: bool,
}

impl Market {
    fn demand_at(&self, price: f64) -> Vec<DemandSpec> {
        let mut rows = Vec::with_capacity(2);
        if let Some(h) = self.history {
            rows.push(DemandSpec {
                source_idx: 0,
                applicable_units: h.units,
                delay_hours: h.delay,
                conditional_units: None,
                backed_units: 0.,
            });
        }
        if let Some(q) = self
            .interest
            .as_ref()
            .and_then(|curve| quantities(&curve.points, &curve.own, price))
        {
            rows.push(DemandSpec {
                source_idx: rows.len() as u32,
                applicable_units: q.applicable_units as f64,
                conditional_units: Some(q.conditional_units as f64),
                backed_units: q.backed_units as f64,
                delay_hours: 0.,
            });
        }
        rows
    }
    pub(super) fn ask(&self, b: &PriceBelief, t: Trader, key: Roll, current: f64) -> AskChoice {
        let all = self.demand_at(1.);
        let units = all.iter().map(|s| s.applicable_units).fold(0., f64::max);
        let delay = all
            .iter()
            .map(|s| s.delay_hours)
            .fold(f64::INFINITY, f64::min);
        let curve = self.interest.is_some();
        let varying = curve && !all.is_empty() && !self.truncated;
        let width = b.sigma();
        let prices = if varying {
            price::ask_grid_prices(b.mu, width, self.buyback)
        } else {
            vec![]
        };
        let rows: Vec<_> = prices.into_iter().map(|p| self.demand_at(p)).collect();
        let per_price: Vec<_> = rows.iter().map(Vec::as_slice).collect();
        let grid = price::prepare_ask_grid(
            b.mu,
            width,
            self.buyback,
            self.keep,
            self.own_trip,
            self.npc_landed,
            !all.is_empty(),
            units,
            delay,
            self.truncated,
            curve,
            t.wait,
            t.assertiveness,
            t.caution,
            &self.rivals,
            &per_price,
            &all,
        );
        let standing = if varying && current > self.buyback {
            self.demand_at(current)
        } else {
            all
        };
        match price::choose_ask_plan(
            &grid,
            self.units,
            self.buyback,
            current,
            Some(&standing),
            &self.rivals,
            self.own_trip,
            self.npc_landed,
            b.mu,
            t.wait,
            t.assertiveness,
            t.caution,
        ) {
            AskPlan::Done(a) => a,
            AskPlan::Roll {
                candidates,
                keep_value,
            } => price::finish_ask_roll(candidates, keep_value, key.sample("ask"))
                .expect("an ask roll has at least one candidate"),
            AskPlan::NeedStanding { .. } => unreachable!("the standing quote was evaluated"),
        }
    }
    pub(super) fn bid(
        &self,
        b: &PriceBelief,
        t: Trader,
        key: Roll,
        current: f64,
        worth: f64,
        cap: f64,
        purchase_cap: f64,
    ) -> Option<f64> {
        let arrivals = if self.truncated {
            0.
        } else {
            self.history.map_or(0., |h| h.arrivals)
        };
        match price::choose_bid_plan(
            b.mu,
            b.sigma(),
            t.assertiveness,
            t.caution,
            t.wait,
            worth,
            cap.min(purchase_cap),
            purchase_cap.is_finite(),
            self.units,
            self.lot.max(1.),
            arrivals,
            current,
        ) {
            BidPlan::Done(c) => Some(c.price),
            BidPlan::Roll(rows) => {
                price::finish_bid_roll(&rows, key.sample("bid")).map(|c| c.price)
            }
            BidPlan::None => None,
        }
    }
}

#[cfg(test)]
mod tests;
