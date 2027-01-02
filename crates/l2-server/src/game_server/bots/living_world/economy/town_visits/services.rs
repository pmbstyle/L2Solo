use super::*;
use crate::game_server::bots::companions::gifts;

#[derive(Clone, Copy)]
pub(super) enum Task {
    Sell,
    Unseal,
    Outfit(u32, i64),
    Market(stores::Quote),
    Smith(smith::Ticket),
    Unload,
    Withdraw(u32),
    Refill(u32, i64),
}

fn shots(b: &BotState) -> Option<Need> {
    let [_, q, ..] = Need::current(b)?;
    (q.id > 0 && q.minimum > 0 && gifts::transferable(b, q.id, None)).then_some(q)
}

fn can_buy(b: &BotState, q: Offer) -> bool {
    q.price > 0 && q.available > 0 && b.adena >= q.price && b.shot_budget.funds(q.id, q.price)
}

impl Counter {
    pub(super) fn plan(
        w: &LoadedWorldData,
        l: &LivingWorld,
        slot: usize,
        city: &'static str,
        now: i64,
        fill: Burden,
        basket: &Basket,
    ) -> Option<Self> {
        let b = &l.bots[slot];
        let shops = &l.suppliers;
        let counter = |purpose, npc, at| Self {
            purpose,
            npc,
            at,
            expires: now.saturating_add(90_000),
            town: city,
        };
        let local = |point| town(point) == Some(city);
        let vault = |task| {
            let (keeper, at) = shops.keepers.local(b, local)?;
            Some(counter(task, keeper, at))
        };
        if fill.heavy {
            if shops.clearance.companion_goods(w, b) {
                // A stocked local grocery is also an NPC resale counter.
                if let Some(q) = shops
                    .local_goods(1060)
                    .filter(|q| q.npc > 0 && local(q.at))
                    .min_by_key(|q| (distance(b, q.at) as i64, q.npc, q.at))
                {
                    return Some(counter(Task::Sell, q.npc, q.at));
                }
            }
            if shops.keepers.has_unload(w, b) {
                return vault(Task::Unload);
            }
            return None;
        }
        if let Some(at) = unsealing::destination(w, shops, b).filter(|&p| local(p)) {
            return Some(counter(
                Task::Unseal,
                crate::game_server::giran_mammon::NPC,
                at,
            ));
        }
        if let Some((ticket, npc, at)) = smith::plan(w, l, b, city, basket) {
            return Some(counter(Task::Smith(ticket), npc, at));
        }
        if let Some(q) = basket.select(w, l, b, city) {
            return Some(counter(Task::Outfit(q.id, q.price), q.npc, q.at));
        }
        let need = shots(b)?;
        if storage::available(b, need.id) > 0
            && let Some(stop) = vault(Task::Withdraw(need.id))
        {
            return Some(stop);
        }
        let q = shops
            .local_goods(need.id)
            .filter(|&q| local(q.at) && can_buy(b, q))
            .min_by_key(|q| (q.price, distance(b, q.at) as i64, q.npc, q.at))?;
        Some(counter(Task::Refill(q.id, q.price), q.npc, q.at))
    }

    pub(super) fn perform(
        self,
        w: &LoadedWorldData,
        l: &mut LivingWorld,
        slot: usize,
        fill: Burden,
        basket: &mut Basket,
    ) -> bool {
        let shops = &mut l.suppliers;
        let b = &mut l.bots[slot];
        let work = &mut l.work;
        if town(self.at) != Some(self.town)
            || distance(b, self.at) > 150.
            || b.loc_z.abs_diff(self.at.2) > 180
        {
            return false;
        }
        match self.purpose {
            Task::Unseal if !fill.heavy && Some(self.at) == shops.mammon => {
                return unsealing::exchange(w, l, slot);
            }
            Task::Smith(ticket) if !fill.heavy => {
                smith::perform(w, l, slot, self, basket, ticket).is_some()
            }
            Task::Outfit(item, price) if !fill.heavy => basket.buy(w, l, slot, self, item, price),
            Task::Sell if fill.heavy => {
                if self.npc == 0
                    || !shops
                        .local_goods(1060)
                        .any(|q| q.npc == self.npc && q.at == self.at)
                {
                    return false;
                }
                shops.clearance.sell_companion_goods(w, b, work)
            }
            Task::Unload if fill.heavy && shops.keepers.valid(self.npc, self.at) => {
                let moved = shops.keepers.unload(w, b, work, &mut shops.materials);
                work.vault_visits += u64::from(moved);
                moved
            }
            Task::Withdraw(id) if !fill.heavy && shops.keepers.valid(self.npc, self.at) => {
                let Some(q) = shots(b).filter(|q| q.id == id) else {
                    return false;
                };
                storage::take_companion_shots(w, b, id, q.missing, work)
            }
            Task::Refill(id, price) if !fill.heavy => {
                let Some(need) = shots(b).filter(|q| q.id == id) else {
                    return false;
                };
                let Some(q) = shops.local_goods(id).find(|&q| {
                    q.at == self.at && q.npc == self.npc && q.price == price && can_buy(b, q)
                }) else {
                    return false;
                };
                purchase(w, b, work, q, need.missing.min(q.available)) > 0
            }
            _ => false,
        }
    }
}
