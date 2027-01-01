//! Bounded cold purchases. Only a free bot at the same spot can sell.
//! No simulated hit, party membership or fight may cross into a sale.
use super::*;
use crate::data_loader::LoadedWorldData;
use crate::game_server::bots::buffs::{self, Book};
use std::collections::HashMap;

const MAX_SALES: u8 = 6;
const PROVIDERS: usize = 16;
const BUYERS: usize = 96;

#[derive(Default)]
pub(super) struct Window {
    end: i64,
    again: i64,
    cursor: usize,
    sold: u8,
}

fn available(b: &BotState) -> bool {
    b.phase == "cold"
        && !b.dead
        && b.hp > 0.
        && !b.spot_id.is_empty()
        && b.party_id.is_none()
        && matches!(b.activity.as_str(), "hunting" | "resting")
        && b.errand.is_none()
        && b.observing_raid.is_none()
        && !is_seated_bot(b)
        && !b.hunt.as_ref().is_some_and(|h| h.engaged())
        && b.profile.is_some()
}

struct Sale {
    book: Book,
    mp: f64,
    price: i64,
    count: usize,
}
fn prepare(seller: &BotState, buyer: &BotState, prices: Prices, at: i64) -> Option<Sale> {
    if seller.id == buyer.id
        || seller.spot_id != buyer.spot_id
        || !available(seller)
        || !available(buyer)
        || !provider(seller)
    {
        return None;
    }
    let now = at.max(0) as u64;
    let recipient = Recipient {
        role: &buyer.role,
        shield: buyer.profile.as_ref()?.stats.shield_p_def > 0.,
        effects: &buyer.buffs.active,
        clock: now,
    };
    let mut skills = select(seller, recipient, now, None);
    let budget = (seller.mp - seller.max_mp * 0.2).max(0.);
    let mut mp = 0.;
    let mut count = 0;
    skills.retain(|spell| {
        let next = mp + spell.cost.max(0.);
        if next > budget || count == 12 {
            return false;
        }
        mp = next;
        count += 1;
        true
    });
    if count == 0 {
        return None;
    }
    let price = prices.price(
        seller,
        Buyer {
            id: buyer.id,
            clan: buyer.clan_id,
        },
        mp,
        count,
        false,
        at,
    );
    if !prices.affordable(price, buyer, at)
        || seller
            .adena
            .checked_add(price)
            .is_none_or(|sum| sum > l2_economy_verified::MAX_ADENA as i64)
    {
        return None;
    }
    // Preflight as a batch, so a conflict in a later family can never leave
    // a free effect or charge for a rejected effect.
    let mut book = buyer.buffs.clone();
    book.expire(now);
    for spell in skills {
        if !book.land(spell, seller.id, now) {
            return None;
        }
    }
    Some(Sale {
        book,
        mp,
        price,
        count,
    })
}

impl LivingWorld {
    pub(in crate::game_server::bots) fn trade_field_buffs(
        &mut self,
        world: &LoadedWorldData,
        at: i64,
    ) {
        let w = &mut self.services.window;
        if at < w.again || self.bots.len() < 2 {
            return;
        }
        if at >= w.end {
            w.end = at.saturating_add(60_000);
            w.sold = 0;
        }
        if w.sold >= MAX_SALES {
            w.again = w.end;
            return;
        }
        w.again = at.saturating_add(3_000);
        // Retain compact slot lists for just the occupied service spots.
        // Project only plausible pairs. A participant is selected at most once
        // in a slice, so the plans below have disjoint ownership.
        let mut spots: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, b) in self.bots.iter().enumerate() {
            if available(b) && b.mp >= b.max_mp * 0.2 && provider(b) {
                let group = spots.entry(&b.spot_id).or_default();
                if group.len() < PROVIDERS {
                    group.push(i);
                }
            }
        }
        if spots.is_empty() {
            return;
        }
        let mut pairs = Vec::new();
        let n = self.bots.len();
        let start = w.cursor % n;
        for k in 0..n {
            let i = (start + k) % n;
            let b = &self.bots[i];
            if !available(b)
                || !b.can_renew(at.max(0) as u64)
                || b.guide_available(at)
                || self.services.halls.destination(b, at).is_some()
            {
                continue;
            }
            if let Some(group) = spots.get(b.spot_id.as_str()) {
                if group.len() == 1 && group[0] == i {
                    continue;
                }
                pairs.push((i, group));
                if pairs.len() == BUYERS {
                    break;
                }
            }
        }
        let mut misses = Vec::new();
        let mut trades = Vec::new();
        let mut used = Vec::new();
        for (i, group) in pairs {
            w.cursor = (i + 1) % n;
            if used.contains(&i) {
                continue;
            }
            let before = trades.len();
            for &j in group {
                if used.contains(&j) {
                    continue;
                }
                if let Some(sale) = prepare(&self.bots[j], &self.bots[i], self.services.prices, at)
                {
                    // A participant cannot spend the same MP or wallet twice
                    // in a single batch. The next sweep observes new balances.
                    trades.push((j, i, sale));
                    used.extend([i, j]);
                    w.sold += 1;
                    break;
                }
            }
            if trades.len() == before {
                misses.push(i);
            }
            if w.sold >= MAX_SALES {
                w.again = w.end;
                break;
            }
        }
        use crate::game_server::bots::living_world::Rebuff;
        for i in misses {
            self.bots[i].chose_rebuff(&mut self.trace, Rebuff::Miss, at);
            self.bots[i].buffs.declined = true;
            self.work.buffer_misses += 1;
        }
        for (j, i, sale) in trades {
            let buyer = self.bots[i].id;
            let seller = self.bots[j].id;
            let s = &mut self.bots[j];
            s.adena += sale.price;
            s.mp -= sale.mp;
            s.remember(buyer, Interaction::BuffService, false, at);
            let b = &mut self.bots[i];
            b.adena -= sale.price;
            b.chose_rebuff(&mut self.trace, Rebuff::Provider(seller), at);
            b.paid_for_buffs(sale.price, seller, at);
            b.buffs = sale.book;
            b.remember(seller, Interaction::BuffService, false, at);
            buffs::recompute(b, world);
            self.bot_visibility.invalidate_stats(buyer);
            self.link_snapshot(buyer);
            self.link_snapshot(seller);
            self.work.cold_buff_sales += 1;
            self.work.buff_revenue += sale.price as u64;
            self.work.buff_service_casts += sale.count as u64;
        }
    }
}
