//! A board introduction is not a remote sale. Two linked itineraries carry
//! the quote until both parties arrive, or either one abandons the meeting.
//! The earlier arrival waits on its existing travel clock, including on reload.
use super::*;
pub(super) mod reserve;
const PATIENCE: i64 = 90_000;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub(super) struct Meeting {
    pub id: u32,
    buyer: i64,
    seller: i64,
    price: i64,
    count: i64,
    key: u64,
}

fn eligible(l: &LivingWorld, b: &BotState) -> bool {
    !b.dead
        && !l.changing_kit(b.id)
        && b.hp > 0.
        && !b.clan_duty()
        && !b.on_ambition()
        && b.observing_raid.is_none()
        && !is_seated_bot(b)
        && b.karma <= 0
        && !l.bot_visibility.is_pve_active(b.id)
        && !l.bot_visibility.is_retaliating(b.id)
        && !l.services.booked(b.id)
}
fn available(l: &LivingWorld, b: &BotState) -> bool {
    matches!(b.activity.as_str(), "hunting" | "traveling")
        && b.errand.is_none()
        && b.kill_progress <= 0.
        && !b.hunt.as_ref().is_some_and(|h| h.engaged())
        && eligible(l, b)
}

fn pair(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    buyer: usize,
    seller: usize,
    id: u32,
    now: i64,
) -> bool {
    let b = &l.bots[buyer];
    let s = &l.bots[seller];
    if buyer == seller || !available(l, s) || !available(l, b) {
        return false;
    }
    let board = &l.suppliers.scrolls;
    let Some(v) = board.venue(id) else {
        return false;
    };
    let at = v.at;
    let (Some(a), Some(z)) = (
        Route::town(b, here(b), at, false),
        Route::town(s, here(s), at, false),
    ) else {
        return false;
    };
    // No prepaid consumable on either route: validate both fares before
    // changing either bot's wallet. Travel itself is still paid normally.
    if a.scroll() || z.scroll() || s.adena < z.fee() || b.adena < a.fee() {
        return false;
    }
    let Some((wanted, n, cash)) = board.buy(w, b, a.fee()) else {
        return false;
    };
    if wanted != id {
        return false;
    }
    let count = quantity(
        w,
        b,
        id,
        v.ask,
        n.min(board.spare(w, s, id)).min(cash / v.ask),
    );
    let money = count * v.ask;
    if count <= 0
        || money <= z.fee()
        || s.adena.saturating_sub(z.fee()).saturating_add(money) > i64::from(i32::MAX)
    {
        return false;
    }
    let deal = Meeting {
        id,
        buyer: b.id,
        seller: s.id,
        price: v.ask,
        count,
        key: hash64((now as u64) ^ (b.id as u64).rotate_left(32) ^ s.id as u64),
    };
    let seller_type = Some(Seller::Meet {
        meeting: deal,
        waiting: false,
    });
    let ok1 = depart(&mut l.bots[buyer], at, seller_type, a, now);
    let ok2 = depart(&mut l.bots[seller], at, seller_type, z, now);
    debug_assert!(ok1 && ok2);
    l.link_snapshot(deal.seller);
    l.link_snapshot(deal.buyer);
    l.work.scroll_meetings += 1;
    l.trace.record(deal.buyer, "meeting", || json!({"phase":"prepared","target":deal.seller,
        "item":deal.id,"unitPrice":deal.price,"planned":deal.count}));
    true
}

pub(super) fn start(l: &mut LivingWorld, w: &LoadedWorldData, idx: usize, now: i64) -> bool {
    let b = &l.bots[idx];
    if !available(l, b) {
        return false;
    }
    let Some((id, _, _)) = l.suppliers.scrolls.buy(w, b, 0) else {
        return false;
    };
    l.work.scroll_buyers += 1;
    if l.suppliers.scrolls.len(id) > 0 {
        l.work.scroll_matches += 1;
    }
    for _ in 0..l.suppliers.scrolls.len(id).min(8) {
        let Some(owner) = l.suppliers.scrolls.next(id) else {
            break;
        };
        let Some(&seller) = l.by_id.get(&owner) else {
            continue;
        };
        if l.suppliers.scrolls.spare(w, &l.bots[seller], id) == 0 {
            continue;
        }
        if pair(l, w, idx, seller, id, now) {
            return true;
        }
        l.suppliers.scrolls.post(id, owner);
    }
    false
}

fn ticket(b: &BotState, d: Meeting) -> Option<bool> {
    let Seller::Meet { meeting, waiting } = b.errand.as_ref()?.seller? else {
        return None;
    };
    (d == meeting && b.activity == "traveling").then_some(waiting)
}

impl LivingWorld {
    /// Party admission has already succeeded. The traveler keeps any
    /// goods purchased so far. Transport was paid at departure. An
    /// unfilled scroll order releases the other actor immediately,
    /// but only when they still hold the same meeting ticket.
    pub(in crate::game_server::bots) fn cancel_personal_trip(&mut self, idx: usize, now: i64) {
        let b = &mut self.bots[idx];
        let Some(trip) = b.errand.take() else { return };
        let id = b.id;
        self.link_snapshot(id);
        let Some(Seller::Meet { meeting: d, .. }) = trip.seller else {
            return;
        };
        let peer = if id == d.buyer {
            d.seller
        } else if id == d.seller {
            d.buyer
        } else {
            return;
        };
        let Some(&j) = self.by_id.get(&peer) else {
            return;
        };
        let other = &mut self.bots[j];
        if ticket(other, d).is_none() {
            return;
        }
        other.errand = None;
        if !other.dead {
            leave_shop(other, now);
        }
        self.work.scroll_canceled += 1;
        self.trace.record(id, "meeting", || json!({"phase":"cancelled","reason":"interrupted",
            "target":peer,"item":d.id}));
        self.link_snapshot(peer);
    }
}

fn settle(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    d: Meeting,
    buyer: usize,
    seller: usize,
    now: i64,
) -> Option<()> {
    let [b, s] = l.bots.get_disjoint_mut([buyer, seller]).ok()?;
    let board = &l.suppliers.scrolls;
    let v = board.venue(d.id)?;
    if d.price != v.ask || d.count < 1 || !near(b, v.at) || !near(s, v.at) || !near(b, here(s)) {
        return None;
    }
    let (id, need, cash) = board.buy(w, b, 0)?;
    if id != d.id
        || need < d.count
        || board.spare(w, s, id) < d.count
        || quantity(w, b, id, d.price, d.count) < d.count
    {
        return None;
    }
    let money = d.price.checked_mul(d.count)?;
    if money > cash || s.adena.checked_add(money)? > i64::from(i32::MAX) {
        return None;
    }
    let items = &mut s.profile.as_mut()?.kit.items;
    let mut left = d.count;
    // Validated all rows above. Debit the specific object ids, never
    // a template amount that might also cover another reserved copy.
    items.retain(|it| {
        if left > 0 && it.self_id == id && scrolls::sellable(it) {
            s.bag.take_object(it);
            left -= 1;
            false
        } else {
            true
        }
    });
    debug_assert_eq!(left, 0);
    consignment::receive(w, b, id, d.count);
    b.adena -= money;
    s.adena += money;
    let (sname, bname) = (s.name.clone(), b.name.clone());
    l.work.scroll_trades += 1;
    l.work.scroll_units += d.count as u64;
    l.work.scroll_volume += money as u64;
    l.log_trade(
        now,
        TradeVenue::Meeting,
        id,
        w.item_wire[&id].name.clone(),
        v.town.clone(),
        d.count,
        d.price,
        d.seller,
        sname,
        d.buyer,
        bname,
    );
    Some(())
}

pub(super) fn arrive(w: &LoadedWorldData, l: &mut LivingWorld, idx: usize, d: Meeting, now: i64) {
    let me = l.bots[idx].id;
    let other = if me == d.buyer { d.seller } else { d.buyer };
    let them = l
        .by_id
        .get(&other)
        .copied()
        .filter(|&j| j != idx && ticket(&l.bots[j], d).is_some());
    let mut ok = false;
    if let Some(j) = them
        && (me == d.buyer || me == d.seller)
        && eligible(l, &l.bots[idx])
        && eligible(l, &l.bots[j])
    {
        let mine = ticket(&l.bots[idx], d);
        let theirs = ticket(&l.bots[j], d);
        let peer = l.bots[j].errand.as_ref().expect("bot has an active errand");
        let timeout = peer.due.max(now).saturating_add(PATIENCE);
        let over = theirs == Some(true) && now > peer.due;
        let b = &mut l.bots[idx];
        let trip = b.errand.as_mut().expect("bot has an active errand");
        if !over && (mine != Some(true) || now <= trip.due) {
            if theirs != Some(true) {
                if mine != Some(true) {
                    trip.seller = Some(Seller::Meet {
                        meeting: d,
                        waiting: true,
                    });
                    trip.due = timeout;
                    trip.start = now;
                    aim(b, here(b), now);
                }
                return;
            }
            let (buyer, seller) = if me == d.buyer { (idx, j) } else { (j, idx) };
            ok = settle(l, w, d, buyer, seller, now).is_some();
        }
    }
    l.trace.record(d.buyer, "meeting", || json!({"phase":if ok {"delivered"}else{"cancelled"},
        "target":d.seller,"item":d.id,"actual":if ok {d.count}else{0}}));
    if !ok {
        l.work.scroll_canceled += 1;
    }
    for i in std::iter::once(idx).chain(them) {
        let b = &mut l.bots[i];
        let id = b.id;
        b.errand = None;
        if !b.dead && b.activity == "traveling" {
            leave_shop(b, now);
        }
        l.link_snapshot(id);
    }
}

#[cfg(test)]
mod tests;
