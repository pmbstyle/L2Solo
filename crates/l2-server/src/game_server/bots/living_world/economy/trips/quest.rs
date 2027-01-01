//! A solo Q503 expedition gets one chance per urgent line before setting
//! out. Reservations only limit competing plans. A missing or stale offer
//! never blocks the quest, and the normal arrival paths debit the buyer.
use super::*;

pub(in crate::game_server::bots::living_world) fn quest_supply(
    world: &LoadedWorldData,
    shops: &mut Suppliers,
    b: &mut BotState,
    next: &mut u8,
    now: i64,
) -> bool {
    if b.dead || b.errand.is_some() || !b.on_ambition() || b.adena <= 0 || b.karma > 0 {
        return false;
    }
    let Some(needs) = Need::current(b) else {
        return false;
    };
    // Arrows, shots and healing. The fourth line is a spare recall scroll.
    for (i, n) in needs[..3].iter().enumerate().skip(usize::from(*next)) {
        *next = (i + 1) as u8;
        if n.minimum <= 0 || n.missing <= 0 {
            continue;
        }
        let offers = shops
            .nearest(b, n.id)
            .into_iter()
            .chain(shops.workshops.find(b, n.id, n.minimum));
        let Some((_, q, route)) = offers
            .filter_map(|mut q| {
                let r = Route::town(b, here(b), q.at, b.spare(SCROLL) > 0)?;
                let budget = b.adena.saturating_sub(r.fee());
                if q.price <= 0 || budget < q.price {
                    return None;
                }
                q.available = quantity(
                    world,
                    b,
                    q.id,
                    q.price,
                    n.missing.min(q.available).min(budget / q.price),
                );
                if q.available < n.minimum {
                    return None;
                }
                let cost = q.price.saturating_mul(n.minimum).saturating_add(r.fee());
                Some(((cost, r.duration), q, r))
            })
            .min_by_key(|(key, _, _)| *key)
        else {
            continue;
        };
        let seller = q.order().map_or(
            Seller::Provision {
                npc: q.npc,
                id: q.id,
                price: q.price,
                target: b.spare(q.id).saturating_add(q.available),
            },
            Seller::Workshop,
        );
        if depart(b, q.at, Some(seller), route, now) {
            if let Seller::Workshop(order) = seller {
                shops.workshops.claim(order);
            }
            return true;
        }
    }
    false
}
