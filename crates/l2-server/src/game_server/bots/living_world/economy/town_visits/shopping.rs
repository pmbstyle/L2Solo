//! Use the character's own wallet and the live NPC catalog. A party
//! leader can end a visit at any time. Only a committed purchase grants
//! authority to wear the delivered object.
use super::*;
use crate::game_server::bots::companions::gifts;
use crate::persistence::ItemRecord;

const MAX_PURCHASES: u8 = 12;

#[derive(Default)]
pub(super) struct Basket {
    place: Option<&'static str>,
    count: u8,
    slots: u32,
    pending: Option<Pending>,
    pub(super) forging: Option<u32>,
}

struct Pending {
    item: u32,
    object: Option<i64>,
}

impl Agenda {
    pub(in crate::game_server::bots::living_world) fn received(
        &mut self,
        owner: i64,
        row: &ItemRecord,
    ) {
        if !self.followers.is_empty()
            && row.amount == 1
            && !row.equipped
            && let Some(p) = self
                .followers
                .get_mut(&owner)
                .and_then(|v| v.basket.pending.as_mut())
            && row.self_id == p.item
            && p.object.is_none()
        {
            p.object = Some(row.id);
        }
    }
}

fn mask(w: &LoadedWorldData, item: u32) -> Option<u32> {
    let slot = w.item_wire.get(&item)?.slot;
    (slot > 0).then(|| 1u32.checked_shl(slot as u32))?
}

impl Basket {
    pub(super) fn enter(&mut self, city: Option<&'static str>) {
        if city != self.place {
            *self = Self {
                place: city,
                ..Default::default()
            };
        }
    }

    pub(super) fn waiting(&mut self, w: &LoadedWorldData, l: &mut LivingWorld, id: i64) -> bool {
        let Some(p) = self.pending.as_ref() else {
            return false;
        };
        let b = &l.bots[l.by_id[&id]];
        if l.receipt.is_some() || !b.bag.is_empty() || l.atomic_rows.contains_key(&id) {
            return true;
        }
        if let Some(object) = p.object
            && l.persist_tx.is_some()
            && gifts::transferable(b, p.item, Some(object))
        {
            l.wear_purchase(w, id, p.item, object);
        }
        self.pending = None;
        true
    }

    fn eligible(&self, w: &LoadedWorldData, b: &BotState, q: Offer) -> bool {
        q.npc > 0
            && q.counter.is_none()
            && q.supplier.is_none()
            && q.available > 0
            && q.price > 0
            && self.count < MAX_PURCHASES
            && self.pending.is_none()
            && mask(w, q.id).is_some_and(|m| self.slots & m == 0)
            && gifts::transferable(b, q.id, None)
            && quantity(w, b, q.id, q.price, 1) == 1
    }

    pub(super) fn select(
        &self,
        w: &LoadedWorldData,
        l: &LivingWorld,
        b: &BotState,
        city: &str,
    ) -> Option<Offer> {
        if !self.can_plan(l, b) {
            return None;
        }
        let shops = &l.suppliers;
        let money = shops.companion_budget(b)?;
        let offers = &shops.towns.get(city)?.gear;
        let priority = wishes::preferred_item(b);
        let fit = gear::Fitting::new(w, b)?;
        let mut best = None;
        let mut score = 0.;
        for &q in offers.iter().take_while(|q| q.price <= money) {
            let Some(gain) = fit.gain(q.id) else { continue };
            if !self.eligible(w, b, q) || town(q.at) != Some(city) {
                continue;
            }
            if priority == Some(q.id) {
                return Some(q);
            }
            if gain > score {
                score = gain;
                best = Some(q);
            }
        }
        best
    }

    pub(super) fn buy(
        &mut self,
        w: &LoadedWorldData,
        l: &mut LivingWorld,
        slot: usize,
        stop: Counter,
        item: u32,
        price: i64,
    ) -> bool {
        let b = &l.bots[slot];
        let Some(q) = self
            .select(w, l, b, stop.town)
            .filter(|q| q.id == item && q.price == price && q.npc == stop.npc && q.at == stop.at)
        else {
            return false;
        };
        let b = &mut l.bots[slot];
        let funded = wishes::preferred_item(b) == Some(item);
        if purchase(w, b, &mut l.work, q, 1) != 1 {
            return false;
        }
        if !funded {
            wishes::consume(b, item, price)
        }
        self.expect(w, item);
        true
    }

    pub(super) fn expect(&mut self, w: &LoadedWorldData, item: u32) {
        self.pending = Some(Pending { item, object: None });
        self.slots |= mask(w, item).expect("selected item has a known slot");
        self.count += 1;
    }

    pub(super) fn existing(&mut self, w: &LoadedWorldData, item: u32, object: i64) {
        self.expect(w, item);
        self.pending.as_mut().expect("purchase is pending").object = Some(object);
    }

    pub(super) fn open(&self, slot: u32) -> bool {
        self.slots & (1 << slot) == 0
    }

    pub(super) fn can_plan(&self, l: &LivingWorld, b: &BotState) -> bool {
        self.count < MAX_PURCHASES
            && self.pending.is_none()
            && !l.pending_training.contains(&b.id)
            && !l.is_trading(b.id)
            && !b.extra_stats.contains_key("nativeOrderItem")
            && b.bag.is_empty()
    }
}
