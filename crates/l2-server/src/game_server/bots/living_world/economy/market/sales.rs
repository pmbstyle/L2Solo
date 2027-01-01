//! One purchase receipt drives a bot's private experience and public
//! demand. Offers, quotes and rejected settlements are never receipts.
use super::*;
use l2_bot_economy_core::market_counters::{CounterKey, TradeDemandEngine};
mod persistence;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(in crate::game_server::bots::living_world) struct Economy {
    pub(super) origins: origin::Origins,
    pub(super) demand: TradeDemandEngine,
    pub(super) cursor: usize,
    pub(super) prune_at: i64,
    changes: persistence::Changes,
    experience: HashMap<(i64, CounterKey), u64>,
}

// The JS history journal feeds prices only from AFK listings (also
// used for board meetings). A workshop fee is not a price for the item.
pub(in crate::game_server::bots::living_world::economy) enum TradeVenue {
    Ask(i32),
    Bid(i32),
    Meeting,
    Service(&'static str),
}

impl Economy {
    pub(in crate::game_server::bots::living_world::economy) fn unlisted_products(
        &self,
    ) -> &HashSet<u32> {
        &self.origins.unlisted_products
    }
}

impl LivingWorld {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::game_server::bots::living_world::economy) fn log_trade(
        &mut self,
        now_ms: i64,
        venue: TradeVenue,
        item_id: u32,
        item_name: String,
        town: String,
        count: i64,
        price: i64,
        seller_id: i64,
        seller_name: String,
        buyer_id: i64,
        buyer_name: String,
    ) {
        let adena = count * price;
        self.chatter.buyers.note(item_id, buyer_id, now_ms);
        let (channel, source, enchant) = match venue {
            TradeVenue::Ask(n) => ("wts", "afk_bot_store", Some(n)),
            TradeVenue::Bid(n) => ("wtb", "afk_bot_buy_store", Some(n)),
            TradeVenue::Meeting => ("meeting", "afk_bot_store", Some(0)),
            TradeVenue::Service(name) => (name, name, None),
        };
        if let Some(quality) = enchant {
            self.market_receipt(
                item_id, price, count, seller_id, buyer_id, &town, now_ms, quality,
            );
        }
        let entry = self
            .market_by_item
            .entry(item_id)
            .or_insert_with(|| (0, 0, 0, item_name.clone()));
        entry.0 = entry.0.saturating_add(1);
        entry.1 = entry.1.saturating_add(count.unsigned_abs());
        entry.2 = entry.2.saturating_add(adena.unsigned_abs());
        self.market_trades = self.market_trades.saturating_add(1);
        self.market_volume = self.market_volume.saturating_add(count.unsigned_abs());
        self.market_adena = self.market_adena.saturating_add(adena);
        let trade_id = self.market_trades;
        self.market_recent.push(json!({
            "id": trade_id,
            "eventKey": format!("native:{trade_id}"),
            "at": now_ms,
            "channel": channel,
            "sourceType": source,
            "selfId": item_id,
            "enchant": enchant,
            "itemName": item_name,
            "quantity": count,
            "unitPrice": price,
            "adena": adena,
            "town": town,
            "seller": {"characterId": seller_id, "name": seller_name},
            "buyer": {"characterId": buyer_id, "name": buyer_name},
        }));
        if self.market_recent.len() > 60 {
            let excess = self.market_recent.len() - 60;
            self.market_recent.drain(0..excess);
        }
    }

    pub(in crate::game_server::bots::living_world) fn prepare_price_data(
        &mut self,
        world: &LoadedWorldData,
        rates: RateProfile,
        now: i64,
    ) {
        self.market_counters.set_server_started_at(now as f64);
        self.board.demand = TradeDemandEngine::new(now as f64, rates.drop / 50.);
        self.board.origins =
            origin::Origins::build(world, rates, &self.suppliers, &mut self.market_counters);
    }

    // Fixed reserves satisfy demand but are neither independent price
    // observations nor opportunities to learn another merchant's prices.
    pub(in crate::game_server::bots::living_world::economy) fn fixed_receipt(
        &mut self,
        item: u32,
        units: i64,
        town: &str,
        now: i64,
    ) {
        if self
            .board
            .demand
            .observe(item, units as f64, town, now as f64, Some(0))
        {
            let key = self.market_counters.counter_of(item);
            self.market_counters.record_flow(key);
            self.board.changes.sale(item, key);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn market_receipt(
        &mut self,
        item: u32,
        price: i64,
        units: i64,
        seller: i64,
        buyer: i64,
        town: &str,
        now: i64,
        enchant: i32,
    ) {
        let first = self.board.origins.prices.get(&item).copied();
        let Some(key) = self.market_counters.record_deal(
            item,
            price as f64,
            units as f64,
            now as f64,
            seller,
            Some(town),
            buyer,
            first,
        ) else {
            return;
        };
        if self
            .board
            .demand
            .observe(item, units as f64, town, now as f64, Some(enchant))
        {
            self.market_counters.record_flow(key);
        }
        self.board.changes.sale(item, key);
        if self.knowledge_disabled {
            return;
        }
        for id in [seller, buyer] {
            let Some(&idx) = self.by_id.get(&id) else {
                continue;
            };
            let n = self.board.knowledge(&self.bots[idx], key);
            self.board.experience.insert((id, key), n.saturating_add(1));
            self.board.changes.learned(id, key);
            if seller == buyer {
                break;
            }
        }
    }

    pub(in crate::game_server::bots::living_world::economy) fn line_filled(
        &mut self,
        owner: i64,
        line: i64,
        revision: u64,
        now: i64,
    ) {
        self.board.changes.settled(line, revision);
        let Some(&i) = self.by_id.get(&owner) else {
            return;
        };
        let b = &mut self.bots[i];
        if let Some(shop) = board::store(b) {
            let v = b.extra_stats.get("nativeLineFills");
            let mut hits = serde_json::Map::new();
            for row in shop.lines.iter().filter(|r| r.count > 0) {
                let key = row.id.to_string();
                let n = v.and_then(|s| s.get(&key)?.as_u64()).unwrap_or_default();
                let next = n.saturating_add(u64::from(row.id == line));
                if next > 0 {
                    hits.insert(key, Value::from(next));
                }
            }
            b.extra_stats
                .insert("nativeLineFills".into(), Value::Object(hits));
        } else {
            b.extra_stats.remove("nativeLineFills");
            b.extra_stats.remove("nativeLineBasis");
        }
        b.signal(&mut self.trace, situations::Event::LineDone, now);
    }

    pub(in crate::game_server::bots) fn player_market_receipt(
        &mut self,
        old: &BotState,
        player: i64,
        name: &str,
        debits: &[(i64, i64)],
        now: i64,
    ) {
        let Some(shop) = old.afk_shop.as_ref().filter(|s| s.city.is_none()) else {
            return;
        };
        for l in &shop.lines {
            let n: i64 = debits
                .iter()
                .filter(|(id, _)| *id == l.id)
                .map(|(_, n)| n)
                .sum();
            if n <= 0 {
                continue;
            }
            self.line_filled(old.id, l.id, shop.revision.saturating_add(1), now);
            let ((seller, seller_name), (buyer, buyer_name)) = if shop.store_type == 1 {
                ((old.id, old.name.as_str()), (player, name))
            } else {
                ((player, name), (old.id, old.name.as_str()))
            };
            self.log_trade(
                now,
                if shop.store_type == 1 {
                    TradeVenue::Ask(l.enchant)
                } else {
                    TradeVenue::Bid(l.enchant)
                },
                l.self_id,
                l.name.clone(),
                old.town.clone(),
                n,
                l.price,
                seller,
                seller_name.to_owned(),
                buyer,
                buyer_name.to_owned(),
            );
        }
    }
}
