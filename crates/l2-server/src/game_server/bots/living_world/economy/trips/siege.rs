//! A supply trip is a real purchase. The mission, remaining shortfall,
//! quote, distance, pack and balance must still match upon arrival.
use super::*;
use crate::game_server::bots::siege::Request;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Ticket {
    pub id: u32,
    clan: i64,
    castle: u32,
    starts: i64,
    until: i64,
    count: i64,
    price: i64,
    source: Source,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Source {
    Npc(u32),
    Workshop(consignment::Order),
    Crystals(i64),
}

impl LivingWorld {
    pub(in crate::game_server::bots) fn prepare_siege(
        &mut self,
        w: &LoadedWorldData,
        idx: usize,
        needs: &[Request],
        now: i64,
    ) -> bool {
        let b = &mut self.bots[idx];
        if b.errand.is_some()
            || b.hunt.as_ref().is_some_and(|h| h.engaged())
            || b.kill_progress > 0.
        {
            return false;
        }
        let shops = &mut self.suppliers;
        for &r in needs {
            let missing = r.target.saturating_sub(b.spare(r.id));
            if missing <= 0 {
                continue;
            }
            let until = r.start.min(now.saturating_add(600_000));
            let crystal = shops.orders.crystals.counter(b.id, r.id, missing).map(
                |(owner, at, available, price)| Offer {
                    id: r.id,
                    npc: 0,
                    supplier: Some(owner),
                    counter: None,
                    at,
                    available,
                    price,
                },
            );
            let offers = shops
                .nearest(b, r.id)
                .or_else(|| shops.orders.npc(r.id))
                .into_iter()
                .chain(shops.workshops.find(b, r.id, 1))
                .chain(crystal);
            let Some((_, q, route)) = offers
                .filter_map(|mut q| {
                    if q.price <= 0 {
                        return None;
                    }
                    let route = Route::town(b, here(b), q.at, b.spare(SCROLL) > 0)?;
                    if now.saturating_add(route.duration) >= until {
                        return None;
                    }
                    let budget = if q.supplier.is_some() && (1459..=1460).contains(&q.id) {
                        gear::budget(shops, b)?
                    } else {
                        b.adena
                    };
                    let affordable = budget.saturating_sub(route.fee()) / q.price;
                    q.available = quantity(
                        w,
                        b,
                        r.id,
                        q.price,
                        q.available.min(missing).min(affordable),
                    );
                    if q.available <= 0 {
                        return None;
                    }
                    let cost = q
                        .price
                        .saturating_mul(q.available)
                        .saturating_add(route.fee());
                    Some((
                        (
                            q.available < missing,
                            cost / q.available,
                            route.duration,
                            q.npc,
                            q.supplier,
                        ),
                        q,
                        route,
                    ))
                })
                .min_by_key(|(key, _, _)| *key)
            else {
                continue;
            };
            let source = match q.order() {
                None => Source::Npc(q.npc),
                Some(order) if (1459..=1460).contains(&r.id) && order.counter.is_none() => {
                    Source::Crystals(order.owner)
                }
                Some(order) => Source::Workshop(order),
            };
            let ticket = Ticket {
                id: r.id,
                clan: r.clan,
                castle: r.castle,
                starts: r.start,
                until,
                count: q.available,
                price: q.price,
                source,
            };
            if depart(b, q.at, Some(Seller::Siege { ticket }), route, now) {
                if let Source::Workshop(order) = source {
                    shops.workshops.claim(order)
                }
                self.detach_bot_from_party(idx);
                return true;
            }
        }
        false
    }
}

pub(super) fn arrive(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    store: Option<&Mutex<WorldStore>>,
    idx: usize,
    t: Ticket,
    goal: Point,
    now: i64,
) {
    let b = &l.bots[idx];
    if now >= t.until || t.count <= 0 || t.price <= 0 || !near(b, goal) {
        return;
    }
    let Some(limit) = l
        .siege
        .supply_limit(b, t.castle, t.clan, t.starts, t.id, now)
    else {
        return;
    };
    let count = limit.saturating_sub(b.spare(t.id)).min(t.count);
    if count <= 0 {
        return;
    }
    match t.source {
        Source::Npc(npc) => {
            let Some(q) = l
                .suppliers
                .quote(b, t.id)
                .or_else(|| l.suppliers.orders.npc(t.id))
                .filter(|q| q.at == goal && q.npc == npc && q.price == t.price)
            else {
                return;
            };
            purchase(w, &mut l.bots[idx], &mut l.work, q, count);
        }
        Source::Crystals(owner) if (1459..=1460).contains(&t.id) => {
            l.trade_crystals(w, idx, t.id, owner, count, t.price, now);
        }
        Source::Workshop(mut order) if order.id == t.id && order.price == t.price => {
            order.units = Some(count);
            if order.counter.is_none() {
                l.buy_from_workshop(w, idx, order, now);
            } else if let Some(store) = store {
                l.trade_at_counter(w, store, idx, order, now);
            }
        }
        _ => {}
    }
}
