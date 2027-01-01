//! The stalls are rebuilt anyway. Diff just their public lines, not all
//! hunters against all items. Bootstrapping the board is silent. An order
//! still has to win a normal review and pass the counter's revision fence.
use super::*;
use l2_bot_economy_core::{
    price_belief as pricing,
    trade_intent_waiters::{
        BuyerWant, MAX_WANTS, MarketBuyerWaitersEngine, PriceOffer, RecordLineSnapshot as Line,
        RecordSnapshot as Record, STORE_TYPE_SELL, WAKES_PER_RECORD, diff_record_offers,
    },
};
use situations::{BUILD, Event};

struct Previous {
    record: Record,
    seen: bool,
}

#[derive(Default)]
pub(in crate::game_server::bots::living_world::economy) struct Audience {
    waiters: MarketBuyerWaitersEngine,
    previous: HashMap<i64, Previous>,
    ready: bool,
    prices: Prices,
    changes: Vec<Change>,
}

struct Change {
    owner: i64,
    posted: Vec<PriceOffer>,
    added: Vec<PriceOffer>,
    filled: bool,
}

fn limits(b: &BotState) -> Option<(f64, f64)> {
    let mut buf = [0.; funding::PACKET_CAPACITY];
    let packet = funding::packet(b.extra_stats.get("money")?, &mut buf)?;
    if !pricing::has_money(packet) {
        return None;
    }
    let rate = pricing::money_price(packet)?;
    let reserve = pricing::refill_reserve(packet)?;
    let escrow = b
        .afk_shop
        .as_ref()
        .filter(|s| s.store_type == 3)
        .map_or(0, |s| s.escrow_adena);
    let available =
        pricing::budget(b.adena as f64, escrow as f64) - funding::clan_credit(b) - reserve;
    (rate > 0. && reserve >= 0. && available >= 1.).then_some((rate, available))
}

impl Suppliers {
    pub(in crate::game_server::bots::living_world::economy) fn watch_purchase(
        &mut self,
        b: &BotState,
    ) {
        let waiting = &mut self.audience.waiters;
        let wants = b
            .extra_stats
            .get("nativePurchase")
            .and_then(|p| p["usefulness"].as_array());
        let Some((rows, (rate, available))) = wants
            .filter(|v| !v.is_empty())
            .and_then(|v| Some((v, limits(b)?)))
        else {
            if waiting.contains_owner(b.id) {
                waiting.unregister(b.id);
            }
            return;
        };
        // A row keeps hours per missing unit. Convert through the same
        // shadow price as the held wallet, once at publication.
        let mut wants = [BuyerWant {
            item_id: 0,
            budget: 0.,
        }; MAX_WANTS];
        let mut used = 0;
        for row in rows.iter().take(40) {
            let Some(id) = row[0]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| n > 0)
            else {
                continue;
            };
            if wants[..used].iter().any(|w| w.item_id == id) {
                continue;
            }
            let Some(hours) = row[2].as_f64().filter(|&h| h > 0.) else {
                continue;
            };
            let seen = self
                .audience
                .prices
                .get(&id)
                .and_then(|set| set.iter().find(|&&(_, owner, _)| owner != b.id))
                .map_or(i64::MAX, |&(v, _, _)| v - 1);
            let budget = (hours / rate).min(available).min(seen as f64);
            if budget < 1. {
                continue;
            }
            wants[used] = BuyerWant {
                item_id: id,
                budget,
            };
            used += 1;
            if used == MAX_WANTS {
                break;
            }
        }
        waiting.register(b.id, &wants[..used]);
    }
}

fn key(q: &Offer) -> i64 {
    q.counter.and_then(|c| c.line).unwrap_or_default()
}

impl Audience {
    pub(super) fn observe(&mut self, seller: &BotState, offers: &[Offer]) {
        if offers.is_empty() {
            return;
        }
        let owner = seller.id;
        let town = (!seller.town.is_empty()).then_some(seller.town.as_str());
        let saved = self.previous.entry(owner).or_insert_with(|| Previous {
            seen: false,
            record: Record {
                owner_id: owner,
                store_type: STORE_TYPE_SELL,
                town: None,
                lines: vec![],
            },
        });
        saved.seen = true;
        let previous = &saved.record;
        if previous.town.as_deref() == town
            && previous.lines.len() == offers.len()
            && offers.iter().zip(&previous.lines).all(|(q, l)| {
                l.line_id == key(q)
                    && l.self_id == q.id
                    && l.count == q.available as f64
                    && l.price == q.price as f64
            })
        {
            return;
        }
        let town = town.map(str::to_owned);
        let record = Record {
            owner_id: owner,
            store_type: STORE_TYPE_SELL,
            lines: offers
                .iter()
                .map(|q| Line {
                    line_id: key(q),
                    store_type: STORE_TYPE_SELL,
                    self_id: q.id,
                    owner_id: owner,
                    town: town.clone(),
                    enchant: 0,
                    count: q.available as f64,
                    price: q.price as f64,
                })
                .collect(),
            town,
        };
        if self.ready {
            let mut added = Vec::new();
            let mut filled = false;
            for line in &record.lines {
                if let Some(old) = previous.lines.iter().find(|l| l.line_id == line.line_id) {
                    filled |= old.self_id == line.self_id && line.count < old.count;
                } else {
                    added.push(PriceOffer {
                        item_id: line.self_id,
                        price: line.price,
                    });
                }
            }
            let posted = diff_record_offers(&record, &previous.lines);
            if filled || !posted.is_empty() || !added.is_empty() {
                self.changes.push(Change {
                    owner,
                    posted,
                    added,
                    filled,
                });
            }
        }
        remove_lines(&mut self.prices, previous);
        for l in &record.lines {
            self.prices.entry(l.self_id).or_default().insert((
                l.price as i64,
                l.owner_id,
                l.line_id,
            ));
        }
        saved.record = record;
    }
}

fn buyers(
    waiters: &mut MarketBuyerWaitersEngine,
    change: &Change,
    bots: &mut [BotState],
    index: &HashMap<i64, usize>,
    trace: &mut crate::game_server::bots::trace::Trace,
    work: &mut BotWork,
    now: i64,
) {
    let mut left = WAKES_PER_RECORD;
    let mut refused = Vec::new();
    for q in &change.posted {
        while left > 0 {
            let candidates =
                waiters.pop_wakes_for_price(q.item_id, q.price, Some(change.owner), left);
            if candidates.is_empty() {
                break;
            }
            for c in candidates {
                let Some(b) = index.get(&c.owner_id).and_then(|&i| bots.get_mut(i)) else {
                    waiters.unregister(c.owner_id);
                    continue;
                };
                // A refused owner must not block lower bids or lose priority.
                if b.dead
                    || b.decisions.mind.woken & BUILD != 0
                    || b.clan_duty()
                    || !wishes::has_plan(b)
                    || b.errand.is_some()
                    || b.karma > 0
                    || !matches!(b.phase.as_str(), "hot" | "cold")
                    || limits(b).is_none_or(|(_, cash)| cash < q.price)
                {
                    refused.push(c);
                    continue;
                }
                b.raise_at(trace, Event::Offer, b.at_work(), q.item_id, now);
                waiters.unregister(c.owner_id);
                work.offer_wakes += 1;
                left -= 1;
            }
        }
        if left == 0 {
            break;
        }
    }
    waiters.restore_waiters(&refused);
}

type Prices = HashMap<u32, std::collections::BTreeSet<(i64, i64, i64)>>;

fn remove_lines(prices: &mut Prices, record: &Record) {
    for l in &record.lines {
        if let Some(set) = prices.get_mut(&l.self_id) {
            set.remove(&(l.price as i64, l.owner_id, l.line_id));
            if set.is_empty() {
                prices.remove(&l.self_id);
            }
        }
    }
}

impl Audience {
    pub(super) fn notify(
        &mut self,
        bots: &mut [BotState],
        index: &HashMap<i64, usize>,
        trace: &mut crate::game_server::bots::trace::Trace,
        work: &mut BotWork,
        now: i64,
    ) {
        self.previous.retain(|&id, saved| {
            if std::mem::take(&mut saved.seen) {
                return true;
            }
            remove_lines(&mut self.prices, &saved.record);
            if let Some(&slot) = index.get(&id) {
                bots[slot].signal(trace, Event::LineDone, now);
            }
            false
        });
        self.ready = true;
        for change in self.changes.drain(..) {
            buyers(&mut self.waiters, &change, bots, index, trace, work, now);
            if change.filled
                && let Some(&slot) = index.get(&change.owner)
            {
                bots[slot].signal(trace, Event::LineDone, now);
            }
            // New lines only. A revised price may alert a waiting buyer,
            // but cannot set two established sellers racing each other.
            let town = self.previous[&change.owner].record.town.as_deref();
            let mut told = HashSet::new();
            for q in &change.added {
                let Some(rows) = self.prices.get(&q.item_id) else {
                    continue;
                };
                let mut quota = WAKES_PER_RECORD;
                let floor = (q.price as i64, i64::MAX, i64::MAX);
                for &(_, other, _) in
                    rows.range((std::ops::Bound::Excluded(floor), std::ops::Bound::Unbounded))
                {
                    if other == change.owner || told.contains(&other) {
                        continue;
                    }
                    let Some(rival) = self.previous.get(&other) else {
                        continue;
                    };
                    if let (Some(a), Some(b)) = (town, rival.record.town.as_deref())
                        && a != b
                    {
                        continue;
                    }
                    let Some(&slot) = index.get(&other) else {
                        continue;
                    };
                    told.insert(other);
                    bots[slot].signal(trace, Event::Undercut, now);
                    work.line_undercuts += 1;
                    quota -= 1;
                    if quota == 0 {
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
