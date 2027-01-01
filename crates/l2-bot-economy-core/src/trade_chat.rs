//! AfkTradeChatSelection and MarketBuyerActivity. Build the price book
//! from every financed offer, including owners who cannot advertise.
use std::collections::HashMap;

pub const SELL: u8 = 1;
pub const BUY: u8 = 3;
const DAY: i64 = 86_400_000;
const ITEM_PAUSE: i64 = 1_200_000;
const OWNER_PAUSE: i64 = 480_000;
const TOWN_PAUSE: i64 = 300_000;
const MAX_HISTORY: usize = 2048;

#[derive(Clone, Copy, Debug)]
pub struct Lot<'a> {
    pub owner: i64,
    pub town: &'a str,
    pub side: u8,
    pub item: u32,
    pub enchant: i32,
    pub price: i64,
    pub count: i64,
    pub escrow: i64,
    pub advertise: bool,
}

impl Lot<'_> {
    fn valid(self, minimum: i64) -> bool {
        self.owner > 0
            && self.item > 0
            && self.price > 0
            && self.price <= i64::from(i32::MAX)
            && self.count > 0
            && self.price.saturating_mul(self.count) >= minimum
            && (self.side == SELL || self.side == BUY && self.escrow >= self.price)
    }
}

#[derive(Default)]
struct Book {
    ask: Option<i64>,
    second: Option<i64>,
    sellers: usize,
    bid: i64,
}

impl Book {
    fn add(&mut self, line: Lot<'_>) {
        if line.side == BUY {
            self.bid = self.bid.max(line.price);
            return;
        }
        self.sellers += 1;
        if self.ask.is_none_or(|a| line.price < a) {
            self.second = self.ask;
            self.ask = Some(line.price);
        } else if self.second.is_none_or(|a| line.price < a) {
            self.second = Some(line.price)
        }
    }

    fn score(&self, l: Lot<'_>, buyers: usize) -> Option<f64> {
        let price = l.price as f64;
        let value = ((price * l.count as f64 + 1.).log10() * 2.).min(10.);
        let best = self.ask.map_or(f64::INFINITY, |v| v as f64);
        if l.side == SELL {
            if price > best * 1.05 {
                return None;
            }
            let deal = self.second.is_some_and(|v| v as f64 >= price * 1.1);
            if self.sellers > 4 && buyers == 0 && self.bid < l.price && !deal {
                return None;
            }
            Some(
                (buyers.min(5) * 12 + usize::from(deal) * 25 + usize::from(self.sellers <= 2) * 12)
                    as f64
                    + value,
            )
        } else {
            if price < self.bid as f64 * 0.95 {
                return None;
            }
            Some(20. + if price >= best * 0.8 { 12. } else { 0. } + value)
        }
    }
}

/// Only the five most recent distinct buyers can affect the capped score.
/// Timestamps use the economic clock, independently of the real chat clock.
#[derive(Default)]
pub struct Demand(HashMap<u32, Vec<(i64, i64)>>);
impl Demand {
    pub fn note(&mut self, item: u32, buyer: i64, at: i64) {
        if buyer <= 0 || item == 0 {
            return;
        }
        let row = self.0.entry(item).or_default();
        row.retain(|&(who, time)| who != buyer && at.saturating_sub(time) < DAY);
        if row.len() == 5 {
            row.remove(0);
        }
        row.push((buyer, at));
    }
    pub fn count(&self, item: u32, now: i64) -> usize {
        self.0.get(&item).map_or(0, |row| {
            row.iter()
                .filter(|&&(_, at)| now.saturating_sub(at) < DAY)
                .count()
        })
    }
}

#[derive(Default)]
pub struct History {
    owners: HashMap<i64, i64>,
    items: HashMap<(u8, u32, i32), i64>,
    towns: HashMap<String, i64>,
    sent: u64,
}

fn remember<K: Eq + std::hash::Hash + Clone>(entries: &mut HashMap<K, i64>, k: K, now: i64) {
    if entries.len() >= MAX_HISTORY
        && !entries.contains_key(&k)
        && let Some((old, _)) = entries.iter().min_by_key(|(_, at)| **at)
    {
        let old = old.clone();
        entries.remove(&old);
    }
    entries.insert(k, now);
}

impl History {
    pub fn owner_ready(&self, id: i64, now: i64, pause: i64) -> bool {
        self.owners
            .get(&id)
            .is_none_or(|&at| now.saturating_sub(at) >= pause)
    }
    pub fn remember_owner(&mut self, id: i64, now: i64) {
        remember(&mut self.owners, id, now);
    }
    pub fn delivered(&mut self, lot: Lot<'_>, now: i64) {
        self.remember_owner(lot.owner, now);
        remember(&mut self.items, (lot.side, lot.item, lot.enchant), now);
        remember(&mut self.towns, lot.town.into(), now);
        self.sent = self.sent.wrapping_add(1);
    }

    pub fn pick(
        &self,
        lots: &[Lot<'_>],
        minimum: i64,
        now: i64,
        pause: i64,
        buyers: impl Fn(u32) -> usize,
    ) -> Option<usize> {
        let side = if self.sent % 3 == 2 { BUY } else { SELL };
        let mut books = HashMap::<(u32, i32), Book>::new();
        for &line in lots {
            if line.valid(minimum) {
                books
                    .entry((line.item, line.enchant))
                    .or_default()
                    .add(line);
            }
        }
        let mut best: Option<(usize, bool, f64)> = None;
        for (index, &l) in lots.iter().enumerate() {
            if !l.advertise
                || !l.valid(minimum)
                || !self.owner_ready(l.owner, now, pause.max(OWNER_PAUSE))
                || self
                    .items
                    .get(&(l.side, l.item, l.enchant))
                    .is_some_and(|&at| now.saturating_sub(at) < ITEM_PAUSE)
            {
                continue;
            }
            let Some(mut score) = books[&(l.item, l.enchant)].score(l, buyers(l.item)) else {
                continue;
            };
            if self
                .towns
                .get(l.town)
                .is_some_and(|&at| now.saturating_sub(at) < TOWN_PAUSE)
            {
                score -= 10.
            }
            let preferred = l.side == side;
            if best.is_none_or(|(i, p, s)| {
                if preferred != p {
                    return preferred;
                }
                score > s || (score == s && (l.owner, l.item) < (lots[i].owner, lots[i].item))
            }) {
                best = Some((index, preferred, score));
            }
        }
        best.map(|(index, _, _)| index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lot(owner: i64, item: u32, price: i64) -> Lot<'static> {
        Lot {
            owner,
            town: "Dion",
            item,
            side: SELL,
            count: 5,
            price,
            enchant: 0,
            escrow: 0,
            advertise: true,
        }
    }
    #[test]
    fn human_asks_and_funded_bids_shape_the_book_but_cannot_speak_for_the_bot() {
        let h = History::default();
        let other = Lot {
            advertise: false,
            ..lot(1, 6, 1000)
        };
        let bid = Lot {
            side: BUY,
            escrow: 799,
            ..lot(3, 6, 800)
        };
        let mut items = [other, lot(2, 6, 1051), bid];
        assert_eq!(h.pick(&items, 3000, 0, 0, |_| 5), None);
        items[1].price = 1050;
        assert_eq!(h.pick(&items, 3000, 0, 0, |_| 0), Some(1));
        items[1].price = 1051;
        items[2].escrow = 4000;
        assert_eq!(h.pick(&items, 3000, 0, 0, |_| 0), Some(2));
        items[1].enchant = 1;
        assert_eq!(h.pick(&items, 3000, 0, 0, |_| 0), Some(1));
    }
    #[test]
    fn different_sellers_share_the_item_pause_and_every_third_slot_prefers_a_bid() {
        let mut h = History::default();
        let lines = [
            lot(1, 3, 5500),
            lot(2, 3, 5500),
            lot(3, 4, 5500),
            lot(4, 5, 5500),
            Lot {
                side: BUY,
                escrow: 50_000,
                ..lot(5, 3, 5500)
            },
        ];
        for (at, expected) in [(0, 0), (100000, 2), (200000, 4), (300000, 3), (1200000, 0)] {
            assert_eq!(h.pick(&lines, 5000, at, 480000, |_| 0), Some(expected));
            h.delivered(lines[expected], at);
        }
    }
    #[test]
    fn crowded_offers_need_demand_or_a_bargain_and_purchases_count_distinct_people() {
        let mut d = Demand::default();
        let mut items = [lot(17, 6, 1000); 6];
        let h = History::default();
        assert_eq!(h.pick(&items, 5000, 0, 0, |_| 0), None);
        for i in 1..=10 {
            d.note(6, i, i);
        }
        d.note(6, 9, 11);
        assert_eq!(d.count(6, 12), 5);
        assert_eq!(h.pick(&items, 5000, 0, 0, |id| d.count(id, 12)), Some(0));
        assert_eq!(d.count(6, DAY + 9), 2);
        assert_eq!(d.count(6, DAY + 11), 0);
        for l in &mut items[1..] {
            l.price = 1100;
        }
        assert_eq!(h.pick(&items, 5000, 0, 0, |_| 0), Some(0));
    }
}
