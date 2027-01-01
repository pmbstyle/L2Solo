//! Autonomously funded clan progression. Each pass handles one clan and at
//! most four contributors. A busy checkpoint or trade defers this work
//! without fencing the world thread against the persistence worker.
use super::*;
pub(in crate::game_server) mod ambition;
pub(in crate::game_server) mod campaign;
mod diplomacy;
pub(in crate::game_server) mod warehouse;
mod reports;
pub(in crate::game_server::bots::living_world) mod tasks;
pub(in crate::game_server) mod strategy;
pub(in crate::game_server) mod titles;
use crate::game_server::bots::loot::Bag;
use crate::game_server::perf::elapsed_us;
use crate::persistence::{
    ItemRecord,
    bot_clans::{Dues, Owner, Transfer},
};
pub(super) use diplomacy::Diplomacy;
use l2_clan_core::contribution;
use std::collections::VecDeque;
use std::io;
use std::time::Instant;

const HOUR: i64 = 3_600_000;
const CONTRIBUTORS: usize = 4;

#[derive(Default)]
pub(super) struct Economy {
    reviews: VecDeque<i64>,
    passes: HashMap<i64, Pass>,
    hunts: HashMap<i64, residence::Sample>,
    cursor: usize,
    founders: recruitment::Search,
    pub(super) retry_intake: bool,
    trial_epoch: Option<String>,
    yield_after_dues: bool,
    warehouse: warehouse::Board,
    tasks: tasks::Board,
}
#[derive(Default)]
struct Pass {
    offset: usize,
    next: i64,
}

impl SimClan {
    fn account(&self) -> Owner {
        Owner {
            clan: self.id,
            leader: self.leader_id,
            level: self.level,
        }
    }
}

impl LivingWorld {
    pub(super) fn review_finances(
        &mut self,
        world: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        now: i64,
    ) {
        for c in &self.clans {
            if !self.finance.reviews.contains(&c.id) {
                self.finance.reviews.push_back(c.id);
            }
        }
        self.run_finance_step(world, store, now);
    }

    pub(super) fn run_finance_step(
        &mut self,
        world: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        now: i64,
    ) {
        let Some(&id) = self.finance.reviews.front() else {
            return;
        };
        let Some(i) = self.clans.iter().position(|c| c.id == id) else {
            self.finance.reviews.pop_front();
            self.finance.passes.remove(&id);
            return;
        };
        let Ok(mut db) = store.try_lock() else {
            self.work.clan_deferrals += 1;
            return;
        };
        if !self.inventory_ready() {
            self.work.clan_deferrals += 1;
            return;
        }
        // During accelerated play there can be hundreds of pending clan
        // slices. Give saves of training, trades and the rolling window a turn.
        if std::mem::take(&mut self.finance.yield_after_dues)
            && (now >= self.next_persist_ms
                || !self.dirty_training.is_empty()
                || !self.atomic_rows.is_empty())
        {
            return;
        }
        self.finance.reviews.pop_front();
        let mut pass = self.finance.passes.remove(&id).unwrap_or_default();
        let mut again = false;
        if pass.next <= now {
            let timer = Instant::now();
            match self.collect_dues(world, &mut db, i, &mut pass, now) {
                Ok(more) => again = more,
                Err(err) => self.finance_failure(id, &err),
            }
            self.work.peak_us.dues = self.work.peak_us.dues.max(elapsed_us(timer));
        }
        if !again {
            let timer = Instant::now();
            match self.promote_clan(&mut db, i, now) {
                Ok(true) => {
                    pass.offset = 0;
                    pass.next = now;
                }
                Ok(false) => (),
                Err(err) => self.finance_failure(id, &err),
            }
            self.work.peak_us.promotion = self.work.peak_us.promotion.max(elapsed_us(timer));
        }
        if again {
            self.finance.reviews.push_back(id);
        }
        self.finance.passes.insert(id, pass);
    }

    pub(super) fn retry_dues(&mut self, id: i64, err: &io::Error) {
        self.finance_failure(id, err);
        self.finance.passes.remove(&id);
        if !self.finance.reviews.contains(&id) {
            self.finance.reviews.push_back(id);
        }
    }

    pub(super) fn finance_failure(&mut self, id: i64, err: &io::Error) {
        // An officer can leave during an auction or a clan can dissolve.
        // A rejected operation consumes neither a wallet nor a bag.
        self.work.clan_refusals += 1;
        if err.kind() != io::ErrorKind::InvalidInput {
            self.work.clan_write_failures += 1;
            eprintln!("[living-world] clan {id} settlement: {err}");
        }
    }
    pub(super) fn owns_balances(&self, b: &BotState) -> bool {
        !self.atomic_rows.contains_key(&b.id)
            && !self.pending_training.contains(&b.id)
            && !self.dirty_training.contains_key(&b.id)
            && !self.services.booked(b.id)
    }

    fn collect_dues(
        &mut self,
        world: &LoadedWorldData,
        db: &mut WorldStore,
        i: usize,
        pass: &mut Pass,
        now: i64,
    ) -> io::Result<bool> {
        let clan = &self.clans[i];
        let mut offset = pass.offset.min(clan.members.len());
        let mut accounts = Vec::new();
        let mut rows = Vec::new();
        let mut changes = Vec::new();
        let mut members = Vec::new();
        for id in &clan.members {
            if let Some(&slot) = self.by_id.get(id) {
                let b = &self.bots[slot];
                if b.clan_id == clan.id && b.phase == "cold" && !b.account.starts_with("bot_craft_")
                {
                    members.push(b.persona.map(|p| p.traits.ambition));
                }
            }
        }
        let rate = contribution::dues_rate(&members);
        for &id in &clan.members[offset..] {
            offset += 1;
            let Some(&slot) = self.by_id.get(&id) else {
                continue;
            };
            let b = &self.bots[slot];
            if b.clan_id != clan.id
                || b.phase != "cold"
                // JS parties locked wallets in another worker. Native
                // groups return their deltas to this thread before dues.
                // Only a real indexed hunt can use this exception.
                || (b.party_id.is_some() && self.hunting_party(id).is_none())
                || matches!(b.activity.as_str(), "raid" | "party_companion" | "pvp" | "siege")
                || b.errand.is_some()
                || b.account.starts_with("bot_craft_")
                || !self.owns_balances(b)
            {
                continue;
            }
            let traits = b.persona.map(|p| p.traits);
            let (empathy, commitment, social, ambition) = (
                traits.map(|t| t.empathy),
                traits.map(|t| t.commitment),
                traits.map(|t| t.sociability),
                traits.map(|t| t.ambition),
            );
            let (free, buying) = self.suppliers.contribution_budget(world, b);
            accounts.push(Dues {
                member: id,
                free,
                rate: contribution::member_rate(rate, empathy, commitment, social, buying, 0.35),
                // Personal investments for the first two levels accrue
                // independently. Do not fund a hall after changing focus.
                investment: if clan.level < 2 || self.strategies.allows(clan.id, "hall") {
                    contribution::invest_fraction(commitment, ambition, buying, 0.35)
                } else {
                    0.
                },
            });
            rows.push(bot_life_row(b, now));
            if !b.bag.is_empty() {
                changes.push(b.bag.changes(id));
            }
            if accounts.len() == CONTRIBUTORS {
                break;
            }
        }
        let more = offset < clan.members.len();
        let queued = !rows.is_empty() && self.persist_tx.is_some();
        if queued {
            self.queue_dues(clan.account(), accounts, rows, now)?;
            self.finance.yield_after_dues = true;
        } else if !rows.is_empty() {
            let (items, transfers) =
                db.settle_bot_dues(clan.account(), &rows, &changes, &accounts, now)?;
            self.accept_clan_batch(&rows, items);
            self.apply_payments(transfers);
        }
        pass.offset = if more { offset } else { 0 };
        if !more {
            pass.next = now.saturating_add(HOUR);
        }
        // A promotion may only inspect money after its transfer committed.
        Ok(more || queued)
    }

    pub(super) fn apply_payments(&mut self, payments: Vec<Transfer>) {
        for t in payments {
            let b = &mut self.bots[self.by_id[&t.member]];
            b.adena -= t.dues + t.investment;
            self.work.clan_payments += 1;
            self.work.clan_dues += t.dues as u64;
            self.work.clan_investments += t.investment as u64;
        }
    }

    pub(super) fn accept_clan_batch(&mut self, rows: &[BotLifeRow], items: Vec<(i64, ItemRecord)>) {
        for (id, item) in items {
            self.bots[self.by_id[&id]].apply_receipt(item);
        }
        for row in rows {
            let b = &mut self.bots[self.by_id[&row.character_id]];
            if !b.bag.is_empty() {
                b.finish_bag();
            }
        }
    }

}

pub(super) mod promotion;
mod recruitment;
mod residence;
#[cfg(test)]
mod tests;
