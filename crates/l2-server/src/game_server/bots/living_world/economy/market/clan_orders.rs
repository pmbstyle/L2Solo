//! Quote against the supplier index. Refresh the exact vendor, line and
//! escrow revision on arrival. A buyer never orders from their own stall.
use super::*;
use crate::persistence::bot_clans::{
    Owner,
    tasks::{Order as Job, market::Purchase},
};

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(in crate::game_server::bots::living_world) struct Listing {
    seller: i64,
    price: i64,
    counter: Counter,
    pub at: Point,
}
impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn quote_for_order(
        &self,
        o: &Job,
        b: &BotState,
        missing: i64,
    ) -> Option<Listing> {
        let q = &o.settings;
        let town = if b.current_region.is_empty() {
            "Giran"
        } else {
            b.current_region.as_str()
        };
        let offers = self.suppliers.workshops.offers(q.item_id);
        if offers.is_empty() {
            return None;
        }
        let purse = self.suppliers.order_budget(b)?;
        offers
            .iter()
            .filter_map(|offer| {
                let counter = offer.counter?;
                let seller = offer.supplier?;
                if b.id == seller
                    || q.purchase(o.spent, purse, offer.price, offer.available, missing) <= 0
                {
                    return None;
                }
                let bot = &self.bots[*self.by_id.get(&seller)?];
                let where_ = if is_valid_town(&bot.town) {
                    bot.town.as_str()
                } else {
                    "Giran"
                };
                if where_ != town
                    || bot.phase != "cold"
                    || !booth(bot)
                    || self.is_trading(bot.id)
                    || !self.owns_balances(bot)
                {
                    return None;
                }
                let route = routes::Route::town(b, (b.loc_x, b.loc_y, b.loc_z), offer.at, false)?;
                if route.fee() > purse.saturating_sub(offer.price) {
                    return None;
                }
                Some(Listing {
                    seller,
                    price: offer.price,
                    counter,
                    at: offer.at,
                })
            })
            .min_by_key(|quote| (quote.price, quote.seller, quote.counter.line))
    }

    pub(in crate::game_server::bots::living_world) fn settle_order_listing(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        owner: Owner,
        o: &Job,
        buyer: usize,
        quote: Listing,
        now: i64,
    ) -> std::io::Result<bool> {
        let Some(&shop) = self.by_id.get(&quote.seller) else {
            return Ok(false);
        };
        let b = &self.bots[buyer];
        let s = &self.bots[shop];
        if b.id == s.id
            || b.clan_id != owner.clan
            || !o.settings.assigned(b.id)
            || b.phase != "cold"
            || s.phase != "cold"
            || !booth(s)
            || !trips::near(b, (s.loc_x, s.loc_y, s.loc_z))
            || !trips::near(b, quote.at)
            || !self.owns_balances(b)
            || !self.owns_balances(s)
            || self.is_trading(b.id)
            || self.is_trading(s.id)
            || b.dead
            || b.clan_duty()
            || b.observing_raid.is_some()
        {
            return Ok(false);
        }
        let Some(mut listing) = market_listing_for_bot(w, s) else {
            return Ok(false);
        };
        let id = o.settings.item_id;
        let counter = quote.counter;
        let escrow = if let Some(a) = &s.afk_shop {
            if counter.shop != a.shop_id || counter.revision != a.revision {
                return Ok(false);
            }
            let Some(line) = a
                .lines
                .iter()
                .find(|l| Some(l.id) == counter.line && l.count > 0 && l.enchant == 0)
            else {
                return Ok(false);
            };
            listing.afk_line_id = Some(line.id);
            listing.self_id = line.self_id;
            listing.name.clone_from(&line.name);
            listing.count = line.count;
            listing.price = line.price;
            Some((a.shop_id, line.id, a.revision))
        } else {
            if counter.shop != 0 || counter.line.is_some() || counter.revision != s.market_revision
            {
                return Ok(false);
            }
            None
        };
        let Some(wire) = w.item_wire.get(&id) else {
            return Ok(false);
        };
        if listing.self_id != id
            || listing.price != quote.price
            || listing.price <= 0
            || wire.class2 == 3
            || self.receipt.is_some()
        {
            return Ok(false);
        }
        let missing = db.order_holdings(o, o.plan["delivery"]["kind"] == "best_upgrade")?;
        let want = o
            .settings
            .amount
            .saturating_sub(missing.amount)
            .saturating_sub(missing.delivered);
        let payable = self.suppliers.order_budget(b).unwrap_or_default();
        let limit = o
            .settings
            .purchase(o.spent, payable, listing.price, listing.count, want);
        let amount = quantity(
            w,
            b,
            id,
            listing.price,
            if wire.stackable { limit } else { limit.min(1) },
        );
        if amount <= 0 || s.adena < 0 {
            return Ok(false);
        }
        let payment = amount * listing.price;
        let Some(next) =
            l2_economy_verified::transfer_adena(b.adena as u64, s.adena as u64, payment as u64)
        else {
            return Ok(false);
        };
        let rows = [bot_life_row(b, now), bot_life_row(s, now)];
        let bags = [b.bag.changes(b.id), s.bag.changes(s.id)];
        let sold = db.purchase_for_order(
            &rows,
            &bags,
            Purchase {
                owner,
                order: o,
                amount,
                price: listing.price,
                buyer: b.id,
                seller: s.id,
                now,
                left: listing.count - amount,
                counter: escrow,
            },
        )?;
        self.accept_clan_batch(&rows, sold.items);
        self.bots[buyer].adena = next.from_adena as i64;
        self.bots[shop].adena = next.to_adena as i64;
        self.apply_counter_sale(buyer, shop, listing, amount, sold.shop, now);
        self.work.clan_order_purchases += 1;
        self.work.clan_order_spent += payment as u64;
        self.wake_order(owner.clan);
        Ok(true)
    }
}
