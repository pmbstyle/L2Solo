//! Only touched counters, items and traders are staged. A later receipt
//! on the same key supersedes the one the writer is about to acknowledge.
use super::*;
use crate::persistence::bot_market::{Batch, Row};
use l2_bot_economy_core::market_counters::CounterKey;

#[derive(Default)]
pub(super) struct Changes {
    sequence: u64,
    settled: Vec<(u64, i64, u64)>,
    items: HashMap<u32, u64>,
    categories: HashMap<CounterKey, u64>,
    traders: HashMap<(i64, CounterKey), u64>,
}

impl Changes {
    fn advance(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }
    pub(super) fn sale(&mut self, id: u32, key: CounterKey) {
        let n = self.advance();
        self.items.insert(id, n);
        self.categories.insert(key, n);
    }
    pub(super) fn learned(&mut self, owner: i64, key: CounterKey) {
        let n = self.advance();
        self.traders.insert((owner, key), n);
    }
    pub(super) fn settled(&mut self, line: i64, revision: u64) {
        let n = self.advance();
        self.settled.push((n, line, revision));
    }
    fn forget(&mut self, id: u32) {
        let n = self.advance();
        self.items.insert(id, n);
    }
    fn ack(&mut self, revision: u64) {
        if revision == 0 {
            return;
        }
        self.settled.retain(|&(n, _, _)| n > revision);
        self.items.retain(|_, n| *n > revision);
        self.categories.retain(|_, n| *n > revision);
        self.traders.retain(|_, n| *n > revision);
    }
}

impl Economy {
    pub(in crate::game_server::bots::living_world::economy::market) fn prune(&mut self, now: i64) {
        self.demand
            .prune_with(now as f64, |id| self.changes.forget(id));
        self.prune_at = now.saturating_add(60_000);
    }
    pub(in crate::game_server::bots::living_world::economy::market) fn knowledge(
        &self,
        b: &BotState,
        key: CounterKey,
    ) -> u64 {
        self.experience
            .get(&(b.id, key))
            .copied()
            .or_else(|| {
                b.extra_stats
                    .get("marketTrades")?
                    .get(key.as_str())?
                    .as_u64()
            })
            .unwrap_or(0)
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn market_changes(&self) -> Batch {
        let updates = &self.board.changes;
        let mut out = Batch::default();
        out.rows
            .reserve(updates.categories.len() + updates.items.len());
        for &key in updates.categories.keys() {
            out.rows.push(Row::category(&self.market_counters, key));
        }
        for &item in updates.items.keys() {
            out.rows
                .push(Row::item(&self.market_counters, &self.board.demand, item));
        }
        for &(owner, key) in updates.traders.keys() {
            if let Some(&n) = self.board.experience.get(&(owner, key)) {
                out.own.push((owner, key, n));
            }
        }
        out.confirmed
            .extend(updates.settled.iter().map(|&(_, line, rev)| (line, rev)));
        if !out.empty() {
            out.revision = updates.sequence;
        }
        out
    }

    pub(in crate::game_server::bots::living_world) fn accept_market_save(&mut self, revision: u64) {
        self.board.changes.ack(revision);
    }

    pub(in crate::game_server::bots::living_world) fn load_market_history(
        &mut self,
        store: &WorldStore,
    ) {
        match store.market_history() {
            Ok(snapshot) => {
                for row in snapshot.rows {
                    row.apply(&mut self.market_counters, &mut self.board.demand);
                }
                for (owner, key, n) in snapshot.own {
                    self.board.experience.insert((owner, key), n);
                }
                match store.pending_market_sales() {
                    Ok(sales) => {
                        for sale in sales {
                            self.market_receipt(
                                sale.item,
                                sale.price,
                                sale.units,
                                sale.seller,
                                sale.buyer,
                                &sale.town,
                                sale.at,
                                sale.enchant,
                            );
                            self.line_filled(sale.owner, sale.line, sale.revision, sale.at);
                        }
                    }
                    Err(e) => eprintln!("[living-world] failed to restore pending sales: {e}"),
                }
                self.hunt_prices
                    .refresh(&self.suppliers, &self.market_counters);
            }
            Err(e) => eprintln!("[living-world] failed to restore market history: {e}"),
        }
    }
}
