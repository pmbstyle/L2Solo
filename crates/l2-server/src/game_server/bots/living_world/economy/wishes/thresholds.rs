//! Cumulative costs for the decision we are actually going to publish.
//! The refill reserve counts once, even for a stock wish paid out of it.
use super::*;
use l2_bot_economy_core::{
    decision_sections::{AffordAtInput, MoneyBaseline, PotionsStockInput, afford_at_of},
    wish_queue::Allocation,
};

#[derive(Default)]
pub(super) struct Goals {
    planned: Option<u32>,
    potions: Option<PotionsStockInput>,
    shot_reserve: f64,
}
impl Goals {
    pub(super) fn read(b: &BotState) -> Self {
        let kit = kit::read(b);
        let planned = b
            .extra_stats
            .get("equipmentPlan")
            .filter(|p| p["strategy"] == "market" && p["status"] == "active")
            .and_then(|p| u32::try_from(p["target"]["selfId"].as_u64()?).ok())
            .filter(|id| *id > 0);
        Self {
            planned,
            potions: kit.as_ref().map(|kit| {
                let p = &kit.potions;
                PotionsStockInput {
                    current: p.current as f64,
                    line: p.line as f64,
                    survival_price: p.list,
                }
            }),
            shot_reserve: kit.map_or(0., |k| k.shots.kit_cost(None)),
        }
    }
    pub(super) fn baseline(
        self,
        terms: Terms,
        plan: &Allocation,
        held: Option<Offer>,
    ) -> MoneyBaseline {
        let wallet = terms.wallet as f64;
        let mut costs = AffordAtInput {
            potions: self.potions,
            ..Default::default()
        };
        let mut funded_at = None;
        let mut cost = terms.reserve as f64;
        for row in &plan.queue {
            cost += row.cash_charge();
            if plan.gap().is_some_and(|g| g.key == row.key) {
                costs.goal_budget = Some(cost);
            }
            if self.planned == Some(row.item_id) && costs.planned_budget.is_none() {
                costs.planned_budget = Some(cost);
            }
            if row.key == "stock:shots" && !row.funded {
                costs.stock_budget = Some(if self.shot_reserve >= row.price {
                    cost.min(row.price)
                } else {
                    cost
                });
            }
            if row.funded
                && held.is_some_and(|q| q.id == row.item_id)
                && cost > 0.
                && cost <= wallet
                && funded_at.is_none()
            {
                funded_at = Some(cost);
            }
        }
        MoneyBaseline {
            afford_at: afford_at_of(&costs, wallet),
            funded_at,
            bag_at: None,
        }
    }
}

pub(super) fn rebase(b: &mut BotState, update: &[f64]) {
    let held = preferred_item(b).and_then(|id| {
        let row = pricing::item_row(update, id)?;
        Some(pricing::refill_reserve(update)? + pricing::funded_cumulative(update, row)?)
    });
    b.rebase_funding(held);
}
