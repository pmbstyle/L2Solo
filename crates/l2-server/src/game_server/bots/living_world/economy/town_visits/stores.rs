//! Physical purchases in player sell stores and escrowed bot stalls.
//! Only active companions inspect visible actors, on the shopping cadence.
//! A path to a stall never reserves a line or debits either wallet.
use super::*;
use crate::game_server::bots::{bot_visibility, companions::gifts};
use crate::game_server::{ConnPhase, private_store};
use crate::persistence::PrivateStoreBuyLineSpec;
use l2_hot_world_core::FLAG_ALIVE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seller {
    Player {
        conn: u64,
        revision: u64,
        object: i64,
        enchant: i16,
    },
    Stall(market::Counter),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Quote {
    owner: i64,
    seller: Seller,
    item: u32,
    price: i64,
    at: Point,
}

fn live(s: &WorldState, owner: i64) -> Option<Point> {
    let a = s.hot_world.get_entity(u32::try_from(owner).ok()?)?;
    (a.flags & FLAG_ALIVE != 0 && a.hp > 0.).then_some((
        a.x.round() as i32,
        a.y.round() as i32,
        a.z.round() as i32,
    ))
}

fn offers(w: &LoadedWorldData, s: &WorldState, mut emit: impl FnMut(Quote)) {
    for (&conn, c) in &s.sessions {
        let (Some(store), Some(actor)) = (&c.private_store, &c.actor) else {
            continue;
        };
        if c.phase != ConnPhase::InWorld
            || store.package_sale
            || store.store_type != private_store::PRIVATE_STORE_SELL
            || actor.private_store_type != private_store::PRIVATE_STORE_SELL
            || s.char_to_conn.get(&actor.char_id) != Some(&conn)
            || c.active_trade.is_some()
        {
            continue;
        }
        let Some(at) = live(s, actor.char_id) else {
            continue;
        };
        for line in &store.items {
            if line.count != 1 || line.object_id <= 0 || line.enchant < 0 {
                continue;
            }
            emit(Quote {
                owner: actor.char_id,
                seller: Seller::Player {
                    conn,
                    revision: store.revision,
                    object: line.object_id,
                    enchant: line.enchant,
                },
                item: line.self_id,
                price: line.price,
                at,
            });
        }
    }
    let l = &s.sim.living;
    for owner in l.bot_visibility.active_ids() {
        let Some(&i) = l.by_id.get(&owner) else {
            continue;
        };
        let seller = &l.bots[i];
        if seller.afk_shop.is_none()
            || seller.phase != "hot"
            || l.changing_kit(owner)
            || l.atomic_rows.contains_key(&owner)
            || l.is_trading(owner)
        {
            continue;
        }
        let Some(at) = live(s, owner) else { continue };
        if distance(seller, at) > 50. || seller.loc_z.abs_diff(at.2) > 100 {
            continue;
        }
        market::counter_offers(w, seller, |q| {
            if let Some(c) = q.counter {
                emit(Quote {
                    owner,
                    seller: Seller::Stall(c),
                    item: q.id,
                    price: q.price,
                    at,
                });
            }
        })
    }
}

fn choice(
    w: &LoadedWorldData,
    s: &WorldState,
    b: &BotState,
    city: &str,
    basket: &Basket,
    npc: Option<(u32, i64)>,
) -> Option<Quote> {
    let l = &s.sim.living;
    if !basket.can_plan(l, b) {
        return None;
    }
    let money = l.suppliers.companion_budget(b)?;
    let fit = gear::Fitting::new(w, b)?;
    let priority = wishes::preferred_item(b);
    let mut chosen = None;
    let mut best =
        npc.and_then(|(item, price)| Some((priority == Some(item), fit.gain(item)?, -price, 0, 0)));
    offers(w, s, |q| {
        if q.owner <= 0
            || q.owner == b.id
            || q.price <= 0
            || q.price > money
            || town(q.at) != Some(city)
        {
            return;
        }
        let Some(wire) = w.item_wire.get(&q.item) else {
            return;
        };
        // The seller sets the asking price. Never let a single inflated
        // line drain the wallet even if the town has no NPC for that item.
        if wire.stackable
            || wire.slot == 0
            || wire.slot > 31
            || !basket.open(wire.slot as u32)
            || !wire.price.is_finite()
            || q.price as f64 > wire.price
            || !gear::validated(w, q.item)
            || !gifts::transferable(b, q.item, None)
            || quantity(w, b, q.item, q.price, 1) != 1
        {
            return;
        }
        let enchant = match q.seller {
            Seller::Player { enchant, .. } => enchant,
            Seller::Stall(_) => 0,
        };
        let Some(gain) = fit.enchanted_gain(q.item, enchant) else {
            return;
        };
        let key = (
            priority == Some(q.item),
            gain,
            -q.price,
            -q.owner,
            -i64::from(q.item),
        );
        if best.is_none_or(|old| key > old) {
            best = Some(key);
            chosen = Some(q);
        }
    });
    chosen
}

pub(super) fn plan(
    w: &LoadedWorldData,
    s: &WorldState,
    slot: usize,
    city: &'static str,
    now: i64,
    basket: &Basket,
    prior: Option<Counter>,
) -> Option<Counter> {
    let npc = match prior.map(|c| c.purpose) {
        Some(Task::Outfit(id, price)) => Some((id, price)),
        Some(Task::Refill(..)) | Some(Task::Withdraw(_)) | None => None,
        _ => return prior,
    };
    choice(w, s, &s.sim.living.bots[slot], city, basket, npc)
        .map(|q| Counter {
            purpose: Task::Market(q),
            npc: 0,
            town: city,
            at: q.at,
            expires: now.saturating_add(90_000),
        })
        .or(prior)
}

pub(super) fn settle(
    w: &LoadedWorldData,
    s: &mut WorldState,
    db: &Arc<Mutex<WorldStore>>,
    slot: usize,
    stop: Counter,
    now: i64,
    basket: &mut Basket,
    out: &mut Vec<OutboundCmd>,
) -> Option<()> {
    let Task::Market(q) = stop.purpose else {
        return None;
    };
    let l = &s.sim.living;
    let b = &l.bots[slot];
    let buyer = b.id;
    let npc = basket.select(w, l, b, stop.town).map(|p| (p.id, p.price));
    if l.receipt.is_some()
        || l.atomic_rows.contains_key(&buyer)
        || l.changing_kit(buyer)
        || distance(b, stop.at) > 150.
        || b.loc_z.abs_diff(stop.at.2) > 180
        || Some(q) != choice(w, s, b, stop.town, basket, npc)
    {
        return None;
    }
    let funded = wishes::preferred_item(b) == Some(q.item);
    let object = match q.seller {
        Seller::Player {
            conn,
            object,
            enchant,
            ..
        } => {
            let line = PrivateStoreBuyLineSpec {
                object_id: object,
                self_id: q.item,
                amount: 1,
                price: q.price,
                expected_enchant: enchant,
                stackable: false,
            };
            let max = b.inventory_limits(w)?.3;
            let name = b.name.clone();
            let item = {
                let mut st = db.try_lock().ok()?;
                if crate::game_server::summon::is_pet_control_item_locked(s, &st, q.owner, object) {
                    return None;
                }
                st.buy_bot_gear_from_live_store(buyer, q.owner, line, max, b.adena, now)
                    .ok()?
            };
            let received = item.id;
            let l = &mut s.sim.living;
            let b = &mut l.bots[slot];
            b.adena -= q.price;
            b.apply_receipt(item);
            wishes::paid(b, &mut l.work, q.item, q.price);
            l.work.counter_trades += 1;
            private_store::publish_companion_purchase(w, db, s, conn, &name, line, out);
            received
        }
        Seller::Stall(counter) => {
            let order = consignment::Order {
                owner: q.owner,
                counter: Some(counter),
                id: q.item,
                price: q.price,
                target: None,
                units: Some(1),
            };
            let l = &mut s.sim.living;
            let (1, received) = l.trade_with_receipt(w, db, slot, order, now)? else {
                return None;
            };
            let sold = l.bots[l.by_id[&q.owner]].afk_shop.is_none();
            if sold {
                private_store::clear_viewer_windows(s, q.owner);
                bot_visibility::broadcast_bot_refresh(s, q.owner, out);
            }
            received?
        }
    };
    if !funded {
        wishes::consume(&mut s.sim.living.bots[slot], q.item, q.price)
    }
    basket.existing(w, q.item, object);
    Some(())
}

#[cfg(test)]
mod tests;
