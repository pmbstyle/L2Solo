//! BotHuntEfficiency.consumedCost: value only the charged shots and
//! healing potions at the bot's replacement price. Beginner grants are free.
use super::*;
use crate::game_server::bots::loot::Bag;
use l2_hot_combat_core::shots::{BLESSED_SPIRITSHOT_BY_RANK, SOULSHOT_BY_RANK, SPIRITSHOT_BY_RANK};

#[derive(Default)]
pub(in crate::game_server::bots::living_world) struct Prices {
    values: HashMap<u32, f64>,
}

impl Prices {
    pub(in crate::game_server::bots::living_world) fn refresh(
        &mut self,
        shops: &economy::Suppliers,
        market: &MarketCountersEngine,
    ) {
        let charges = SOULSHOT_BY_RANK
            .into_iter()
            .chain(SPIRITSHOT_BY_RANK)
            .chain(BLESSED_SPIRITSHOT_BY_RANK);
        for id in charges
            .map(|(_, id)| id as u32)
            .chain([1060, 727, 1061, 1539, 1540])
        {
            self.values.insert(id, shops.replacement(id, market));
        }
    }
    pub(in crate::game_server::bots::living_world) fn price(&self, id: u32) -> Option<f64> {
        self.values.get(&id).copied()
    }

    pub(super) fn consumed(&self, bag: &Bag) -> f64 {
        bag.edits
            .iter()
            .filter(|e| e.amount < 0)
            .filter_map(|e| {
                self.values
                    .get(&e.self_id)
                    .map(|price| *price * -(e.amount as f64))
            })
            .sum()
    }
}
