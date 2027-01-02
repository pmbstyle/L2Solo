//! A quote records the exact seller revision and line. Walking there
//! reserves demand, never the item. Both players and other bots can take
//! the last unit while a buyer is traveling.
use super::*;
use consignment::Order;
mod board;
mod clan_orders;
mod origin;
mod pricing;
mod review;
mod sales;
pub(super) use board::Vendors;
pub(in crate::game_server::bots::living_world) use sales::Economy;
pub(super) use sales::TradeVenue;
pub(super) mod wake;
pub(in crate::game_server::bots::living_world) use clan_orders::Listing;

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub(super) struct Counter {
    shop: i64,
    revision: u64,
    line: Option<i64>,
}

fn booth(b: &BotState) -> bool {
    !b.dead
        && b.activity == "merchant"
        && b.merchant_title.is_some()
        && !l2_world_data::restart::closes_towns(b.karma)
        && b.afk_shop
            .as_ref()
            .is_none_or(|s| s.city.is_none() && s.store_type == 1 && !s.package_sale)
}

pub(super) fn counter_offers(world: &LoadedWorldData, b: &BotState, mut emit: impl FnMut(Offer)) {
    if !booth(b) {
        return;
    }
    let mut put = |id, price, count, counter| {
        if !matches!(id, 0 | 57 | 5789 | 5790) && price > 0 && count > 0 {
            emit(Offer {
                id,
                price,
                available: count,
                npc: 0,
                supplier: Some(b.id),
                at: (b.loc_x, b.loc_y, b.loc_z),
                counter: Some(counter),
            });
        }
    };
    if let Some(shop) = &b.afk_shop {
        for line in &shop.lines {
            if line.enchant != 0 {
                continue;
            }
            put(
                line.self_id,
                line.price,
                line.count,
                Counter {
                    shop: shop.shop_id,
                    line: Some(line.id),
                    revision: shop.revision,
                },
            );
        }
    } else if let Some(row) = market_listing_for_bot(world, b) {
        put(
            row.self_id,
            row.price,
            row.count,
            Counter {
                shop: 0,
                line: None,
                revision: b.market_revision,
            },
        );
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn rebuild_counters(
        &mut self,
        world: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        now: i64,
    ) {
        // refresh_workshops just rebuilt the supplier index. Append public
        // offers for each real line including the ones beyond the first page.
        let shops = &mut self.suppliers.workshops;
        let mut gear = HashSet::new();
        let mut any = false;
        let mut record = Vec::new();
        for seller in &self.bots {
            if seller.activity != "merchant" {
                continue;
            }
            record.clear();
            counter_offers(world, seller, |q| record.push(q));
            self.suppliers.audience.observe(seller, &record);
            if seller.phase != "cold" {
                continue;
            }
            for &q in &record {
                any = true;
                if world
                    .item_wire
                    .get(&q.id)
                    .is_some_and(|w| !w.stackable && w.slot > 0)
                    && gear::validated(world, q.id)
                {
                    gear.insert(q.id);
                }
                shops.by_item.entry(q.id).or_default().push(q);
            }
        }
        self.suppliers.audience.notify(
            &mut self.bots,
            &self.by_id,
            &mut self.trace,
            &mut self.work,
            now,
        );
        if !any {
            return;
        }
        if !gear.is_empty() {
            shops.gear.retain(|&(_, id)| !gear.contains(&id));
            for id in gear {
                if let Some(price) = shops.offers(id).iter().map(|q| q.price).min() {
                    shops.gear.push((price, id));
                }
            }
            shops.gear.sort_unstable();
        }
        for order in self
            .bots
            .iter()
            .filter_map(|b| b.errand.as_ref()?.order())
            .filter(|o| o.counter.is_some())
        {
            shops.claim(order);
        }
        // Residents already browsing a plaza can take a small top-up.
        // Remote hunters must go through a priced errand like every other sale.
        if self.bots.is_empty() {
            return;
        }
        let start = (now.max(0) as usize / 5000) % self.bots.len();
        for offset in 0..self.bots.len() {
            let idx = (start + offset) % self.bots.len();
            let b = &self.bots[idx];
            if b.activity != "shopping"
                || b.phase != "cold"
                || b.dead
                || b.adena <= 0
                || b.errand.is_some()
            {
                continue;
            }
            let Some(needs) = Need::current(b) else {
                continue;
            };
            let Some(order) = needs.iter().filter(|n| n.missing > 0).find_map(|need| {
                let mut q = self
                    .suppliers
                    .workshops
                    .offers(need.id)
                    .iter()
                    .copied()
                    .filter(|q| {
                        q.counter.is_some()
                            && q.available > 0
                            && distance(b, q.at) <= trips::REACH
                            && b.loc_z.abs_diff(q.at.2) <= 300
                            && b.adena >= q.price
                            && b.shot_budget.funds(q.id, q.price)
                    })
                    .min_by_key(|q| (q.price, q.supplier))?;
                if q.counter?.line.is_some() {
                    q.available = (q.available / 4).max(1);
                }
                q.order()
            }) else {
                continue;
            };
            if self
                .trade_at_counter(world, store, idx, order, now)
                .is_some()
            {
                break;
            }
        }
    }

    pub(super) fn trade_at_counter(
        &mut self,
        world: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        buyer_idx: usize,
        order: Order,
        now_ms: i64,
    ) -> Option<i64> {
        self.trade_with_receipt(world, store, buyer_idx, order, now_ms)
            .map(|(count, _)| count)
    }

    pub(super) fn trade_with_receipt(
        &mut self,
        world: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        buyer_idx: usize,
        order: Order,
        now_ms: i64,
    ) -> Option<(i64, Option<i64>)> {
        self.finish_checkpoint(false);
        let counter = order.counter?;
        let seller_id = order.owner;
        let seller_idx = *self.by_id.get(&seller_id)?;
        let b = self.bots.get(buyer_idx)?;
        let seller = &self.bots[seller_idx];
        let companion = b.activity == "party_companion" && b.phase == "hot";
        let available = if companion {
            seller.phase == "hot"
                && seller.afk_shop.is_some()
                && self.bot_visibility.is_tracked(seller.id)
                && !self.changing_kit(seller.id)
                && !self.changing_kit(b.id)
                && !self.is_trading(b.id)
                && !self.is_trading(seller.id)
                && self
                    .suppliers
                    .companion_budget(b)
                    .is_some_and(|money| money >= order.price)
        } else {
            (b.fetching() || matches!(b.activity.as_str(), "traveling" | "shopping"))
                && b.phase == "cold"
                && seller.phase == "cold"
        };
        if b.dead
            || b.id == seller_id
            || b.observing_raid.is_some()
            || !available
            || is_seated_bot(b)
            || l2_world_data::restart::closes_towns(b.karma)
            || distance(b, (seller.loc_x, seller.loc_y, seller.loc_z)) > trips::REACH
            || b.loc_z.abs_diff(seller.loc_z) > 300
            || !booth(seller)
            || self.atomic_rows.contains_key(&b.id)
            || self.atomic_rows.contains_key(&seller_id)
        {
            return None;
        }
        let mut listing = market_listing_for_bot(world, seller)?;
        let stackable = if let Some(shop) = &seller.afk_shop {
            if counter.shop != shop.shop_id || counter.revision != shop.revision {
                return None;
            }
            let line = shop
                .lines
                .iter()
                .find(|l| Some(l.id) == counter.line && l.enchant == 0 && l.count > 0)?;
            listing.afk_line_id = counter.line;
            listing.self_id = line.self_id;
            listing.name.clone_from(&line.name);
            listing.count = line.count;
            listing.price = line.price;
            line.stackable
        } else {
            if counter.line.is_some()
                || counter.shop != 0
                || counter.revision != seller.market_revision
            {
                return None;
            }
            true
        };
        if listing.price != order.price
            || listing.price <= 0
            || listing.self_id != order.id
            || matches!(order.id, 0 | 57 | 5789 | 5790)
            || order.target.is_some()
            || world
                .item_wire
                .get(&listing.self_id)
                .is_some_and(|m| m.stackable != stackable)
        {
            return None;
        }
        let current_stock = listing.count;
        let need = if b.fetching() {
            // A specific request from the leader, independent of the usual
            // restock thresholds. A partial delivery cannot be substituted.
            order.units?
        } else if stackable {
            if !b.shot_budget.funds(order.id, order.price) {
                return None;
            }
            if self
                .suppliers
                .quote(b, order.id)
                .is_some_and(|q| q.price < order.price)
            {
                return None;
            }
            let missing = Need::current(b)?.iter().find(|n| n.id == order.id)?.missing;
            kit::allowed(b, order.id, order.price, missing)
        } else if self.suppliers.scrolls.venue(order.id).is_some() {
            let (id, missing, money) = self.suppliers.scrolls.buy(world, b, 0)?;
            if id != order.id || order.price > money {
                return None;
            }
            missing
        } else {
            if !gear::worth_buying(world, &self.suppliers, b, order.id, order.price) {
                return None;
            }
            1
        };
        let want = need
            .min(order.units?)
            .min(current_stock)
            .min(b.adena / order.price);
        if want <= 0 || !b.can_receive(world, listing.self_id, want, stackable) {
            return None;
        }
        let count = if world.item_wire.contains_key(&order.id) {
            quantity(world, b, order.id, order.price, want)
        } else {
            want
        };
        if count <= 0 || seller.adena < 0 || (b.fetching() && Some(count) != order.units) {
            return None;
        }
        let adena = count.checked_mul(listing.price)?;
        let next =
            l2_economy_verified::transfer_adena(b.adena as u64, seller.adena as u64, adena as u64)?;
        let remaining_stock = current_stock.saturating_sub(count);
        // Atomically settle real afk_trade_lines + buyer/seller bot_life_state
        // wallets (and seller hunting transition on fill) BEFORE mutating memory.
        let buyer_id_for_db = self.bots[buyer_idx].id;
        let buyer_adena_snapshot = self.bots[buyer_idx].adena;
        let seller_adena_snapshot = self.bots[seller_idx].adena;
        let mut delivered = None;
        let afk_update = if let Some(shop) = self.bots[seller_idx].afk_shop.as_ref() {
            let afk_line_id = listing.afk_line_id?;
            let (shop_id, expected_rev) = (shop.shop_id, shop.revision);
            // A routine background market fill can wait until the next
            // review. Never hold up the game loop behind a checkpoint.
            if self.receipt.is_some() {
                return None;
            }
            let settlement = ColdAfkSellSettlement {
                shop_id,
                owner_id: seller_id,
                buyer_id: buyer_id_for_db,
                line_id: afk_line_id,
                new_count: remaining_stock,
                adena,
                expected_revision: expected_rev,
                buyer_adena_snapshot: Some(buyer_adena_snapshot),
                seller_adena_snapshot: Some(seller_adena_snapshot),
                now_ms,
            };
            let res = match store.try_lock() {
                Ok(mut st) => match st.buy_cold_bot_afk_line(&settlement) {
                    Ok(outcome) => outcome,
                    Err(err) => {
                        eprintln!(
                            "[living-world] settle_cold_bot_afk_sell_line failed for shop {shop_id}: {err}"
                        );
                        None
                    }
                },
                Err(std::sync::TryLockError::WouldBlock) => None,
                Err(err) => {
                    eprintln!(
                        "[living-world] WorldStore lock poisoned during cold AFK sell for shop {shop_id}: {err}"
                    );
                    None
                }
            };
            let (new_rev, filled, received) = res?;
            for row in received {
                if !stackable && row.self_id == order.id && row.amount == 1 && !row.equipped {
                    delivered = Some(row.id);
                }
                self.bots[buyer_idx].apply_receipt(row);
            }
            Some((new_rev, filled))
        } else {
            // Legacy in-memory merchants use the same batched bag and
            // wallet checkpoint as loot. Their stock lives in the snapshot.
            self.bots[buyer_idx]
                .bag
                .push(crate::persistence::AddItemSpec {
                    self_id: listing.self_id,
                    name: listing.name.clone(),
                    amount: count,
                    enchant: 0,
                    stackable,
                    slot: world
                        .item_wire
                        .get(&listing.self_id)
                        .map_or(0, |m| m.slot as i32),
                });
            None
        };
        self.bots[buyer_idx].adena = next.from_adena as i64;
        self.bots[seller_idx].adena = next.to_adena as i64;
        self.apply_counter_sale(buyer_idx, seller_idx, listing, count, afk_update, now_ms);
        Some((count, delivered))
    }

    /// A personal purchase and a purchase for a clan consume exactly the
    /// same listing revision, seat, shop view and trade counters.
    fn apply_counter_sale(
        &mut self,
        buyer_idx: usize,
        seller_idx: usize,
        listing: MarketListing,
        count: i64,
        afk_update: Option<(u64, bool)>,
        now_ms: i64,
    ) {
        let seller_id = listing.owner_id;
        let remaining_stock = listing.count - count;
        wishes::paid(
            &mut self.bots[buyer_idx],
            &mut self.work,
            listing.self_id,
            count * listing.price,
        );
        let is_afk_shop = afk_update.is_some();
        let adena = count * listing.price;
        let buyer_id = self.bots[buyer_idx].id;
        let buyer_name = self.bots[buyer_idx].name.clone();
        let shop_closed = if let Some((new_rev, filled)) = afk_update {
            if let Some(shop) = self.bots[seller_idx].afk_shop.as_mut() {
                shop.revision = new_rev;
                if let Some(line) = shop
                    .lines
                    .iter_mut()
                    .find(|l| Some(l.id) == listing.afk_line_id)
                {
                    line.count = remaining_stock;
                }
            }
            if filled {
                self.bots[seller_idx].afk_shop = None;
            }
            filled
        } else {
            self.bots[seller_idx].market_stock = Some(remaining_stock);
            self.bots[seller_idx].market_revision =
                self.bots[seller_idx].market_revision.saturating_add(1);
            remaining_stock == 0
        };
        if shop_closed && !self.return_dealer_to_seat(seller_idx, now_ms) {
            self.bots[seller_idx].merchant_title = None;
            self.bots[seller_idx].activity = "hunting".to_string();
            self.bots[seller_idx].activity_started_ms = now_ms;
            let salt = (seller_id as u64) ^ (now_ms as u64);
            apply_spot(
                &mut self.bots[seller_idx],
                &self.spots,
                &self.hunt_index,
                salt,
                true,
            );
            let seller = &mut self.bots[seller_idx];
            seller.route.clear();
            seller.move_started_ms = now_ms;
            seller.move_ends_ms = now_ms;
            reset_move_progress(seller, now_ms);
            reset_bot_resolve_window(seller, now_ms);
            self.market.retain(|l| l.owner_id != seller_id);
            self.shop_places.release(&format!("bot:{seller_id}"));
            self.shop_places.release(&format!("afk:{seller_id}"));
        } else if let Some(l) = self
            .market
            .iter_mut()
            .find(|l| l.owner_id == seller_id && l.afk_line_id == listing.afk_line_id)
        {
            l.count = remaining_stock;
        }

        if let (Some((revision, _)), Some(line)) = (afk_update, listing.afk_line_id) {
            self.line_filled(seller_id, line, revision, now_ms);
        }
        self.log_trade(
            now_ms,
            if is_afk_shop {
                TradeVenue::Ask(0)
            } else {
                TradeVenue::Service("private_store")
            },
            listing.self_id,
            listing.name,
            listing.town,
            count,
            listing.price,
            seller_id,
            listing.owner_name,
            buyer_id,
            buyer_name,
        );

        if !is_afk_shop {
            self.link_snapshot(buyer_id);
            self.link_snapshot(seller_id);
        }
        if self.suppliers.scrolls.venue(listing.self_id).is_some() {
            self.work.scroll_trades += 1;
            self.work.scroll_units += count as u64;
            self.work.scroll_volume += adena as u64;
        }
        self.work.counter_trades += 1;
        // Every line of this view shares one revision. A stale request
        // may not consume a second purchase after a competing fill.
        for row in self.suppliers.workshops.by_item.values_mut().flatten() {
            if row.supplier == Some(seller_id) && row.counter.is_some() {
                row.available = 0;
            }
        }
    }
}
