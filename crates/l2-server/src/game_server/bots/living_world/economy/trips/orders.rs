//! One physical errand per customer. Check the remaining bill after every
//! delivery and revalidate the current leg at the actual counter. No receipt
//! is inferred from a trip, and a different quote needs a new decision.
use super::super::orders::{Funding, Quote};
use super::*;
use serde::{Deserialize, Serialize};

pub(super) mod crystals;
mod manufacture;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Ticket {
    goal: i32,
    product: u32,
    remaining: i64,
    legs: u8,
    task: Task,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Task {
    CrystalLot {
        owner: i64,
        id: u32,
        price: i64,
        count: i64,
    },
    PickUp {
        keeper: u32,
    },
    Supplies {
        id: u32,
        npc: u32,
        count: i64,
        price: i64,
    },
    BuyScrap {
        id: u32,
        vendor: u32,
        count: i64,
        price: i64,
    },
    Exchange {
        id: u32,
        npc: u32,
        count: i64,
        cost: i64,
    },
    Convert {
        id: u32,
        count: i64,
        after: i64,
        crystal: u32,
        personal: bool,
    },
    Make {
        owner: i64,
        recipe: i32,
        batches: i64,
        fee: i64,
    },
}

impl Ticket {
    pub(super) fn item(self) -> u32 {
        self.product
    }
    pub(super) fn purpose(self) -> &'static str {
        match self.task {
            Task::PickUp { .. } => "Collect materials",
            Task::Supplies { .. } => "Craft supplies",
            Task::BuyScrap { .. } | Task::CrystalLot { .. } | Task::Exchange { .. } => {
                "Crystal supplies"
            }
            Task::Convert { .. } => "Crystallization",
            Task::Make { .. } => "Craft order",
        }
    }
}

fn next(shops: &Suppliers, b: &BotState, q: &Quote) -> Option<(Task, Point)> {
    let dir = &shops.orders;
    let basket = &q.basket;
    if let Some((&id, &units)) = basket.buy.range(1460..=1462).next() {
        let (owner, at, count, price) = dir.crystals.counter(b.id, id, units)?;
        return Some((
            Task::CrystalLot {
                owner,
                id,
                count,
                price,
            },
            at,
        ));
    }
    if !basket.withdraw.is_empty() || !basket.buy.is_empty() {
        let (keeper, at) = shops.keepers.nearest(b)?;
        return Some((Task::PickUp { keeper }, at));
    }
    if let Some(f) = q.funding {
        return match f {
            Funding::Scrap(
                luxury::Stage::Buy {
                    id,
                    vendor,
                    count,
                    price,
                },
                at,
            ) => Some((
                Task::BuyScrap {
                    id,
                    vendor,
                    count,
                    price,
                },
                at,
            )),
            Funding::Exchange(p, count) => Some((
                Task::Exchange {
                    id: p.id,
                    npc: p.npc,
                    count,
                    cost: p.cost,
                },
                p.at,
            )),
            _ => None,
        };
    }
    if let Some((&id, &count)) = basket.shop.first_key_value() {
        let npc = dir.npc(id)?;
        return Some((
            Task::Supplies {
                id,
                npc: npc.npc,
                count,
                price: npc.price,
            },
            npc.at,
        ));
    }
    let w = basket.make.first()?;
    let seller = dir.maker(b.id, w.recipe)?;
    if w.fee != seller.price {
        return None;
    }
    let batches = w.batches.min(seller.capacity);
    Some((
        Task::Make {
            recipe: w.recipe,
            owner: seller.owner,
            batches,
            fee: w.fee,
        },
        seller.at,
    ))
}

fn launch(
    shops: &mut Suppliers,
    b: &mut BotState,
    ticket: Ticket,
    at: Point,
    now: i64,
    available: i64,
    claims: Vec<super::super::orders::Claim>,
) -> bool {
    let Some(route) = Route::town(b, here(b), at, b.spare(SCROLL) > 0) else {
        return false;
    };
    if route.fee() > available {
        return false;
    }
    if !depart(b, at, Some(Seller::Commission { ticket }), route, now) {
        return false;
    }
    shops.update_holds(&claims, true);
    b.errand.as_mut().expect("bot has an active errand").claims = claims;
    true
}

fn eligible(b: &BotState) -> bool {
    b.level >= 20
        && !b.dead
        && b.kills > 0
        && !b.on_ambition()
        && !b.clan_duty()
        && b.observing_raid.is_none()
        && !is_seated_bot(b)
        && !l2_world_data::restart::closes_towns(b.karma)
}

pub(super) fn visit(
    world: &LoadedWorldData,
    shops: &mut Suppliers,
    b: &mut BotState,
    work: &mut BotWork,
    now: i64,
) -> bool {
    if !eligible(b) || b.kill_progress > 0. || b.adena < 10000 {
        return false;
    }
    let Some(funds) = gear::budget(shops, b) else {
        return false;
    };
    // Bound expensive candidate searches after a simultaneous thaw.
    // The next visit of a deferred bot is staggered. Paid trips, combat
    // and ordinary refills have their own independent schedules.
    if work.craft_review_window.0 != now {
        work.craft_review_window = (now, 0);
    }
    if work.craft_review_window.1 >= 8 {
        work.craft_deferred += 1;
        b.next_review_ms = b
            .next_review_ms
            .min(now.saturating_add(4000 + (hash64(b.id as u64 ^ now as u64) % 10000) as i64));
        return false;
    }
    work.craft_review_window.1 += 1;
    work.craft_reviews += 1;
    let Some(q) = shops.orders.choose(shops, b, world, funds) else {
        work.craft_projects += u64::from(shops.defer_project(world, b, now));
        return false;
    };
    let Some((task, at)) = next(shops, b, &q) else {
        return false;
    };
    let ticket = Ticket {
        goal: q.goal,
        product: shops.orders.catalog.recipes[&q.goal].output,
        task,
        remaining: q.total,
        legs: 96,
    };
    if !wishes::competes(world, shops, b, ticket.product, q.total) {
        return false;
    }
    let Some(claims) = shops.reserve_order(b, &q.basket) else {
        return false;
    };
    if !launch(shops, b, ticket, at, now, funds - q.total, claims) {
        return false;
    }
    b.project_status(ticket.product, "active");
    work.craft_trips += 1;
    true
}

fn quote(
    shops: &Suppliers,
    world: &LoadedWorldData,
    b: &BotState,
    t: Ticket,
    public: bool,
) -> Result<(Quote, i64), &'static str> {
    if !eligible(b)
        || t.legs == 0
        || t.remaining < 0
        || shops
            .orders
            .catalog
            .recipes
            .get(&t.goal)
            .is_none_or(|r| r.output != t.product)
    {
        return Err("order expired");
    }
    let funds = gear::budget(shops, b).ok_or("inventory not ready")?;
    let q = shops
        .orders
        .pending(shops, b, world, t.goal, funds.min(t.remaining), public)
        .ok_or("remaining bill unavailable")?;
    Ok((q, funds))
}

// Each committed leg either ends the order or leaves the next physical
// destination in the same checkpoint. Waiting for an object id is bounded.
pub(super) fn arrive(
    world: &LoadedWorldData,
    l: &mut LivingWorld,
    idx: usize,
    t: Ticket,
    now: i64,
) {
    let b = &mut l.bots[idx];
    if b.bag.edits.iter().any(|e| !e.stackable && e.amount > 0)
        && b.errand
            .as_ref()
            .is_some_and(|trip| now <= trip.due.saturating_add(120000))
    {
        return;
    }
    let Some(trip) = b.errand.take() else { return };
    l.suppliers.update_holds(&trip.claims, false);
    let result = settle(world, l, idx, t, trip.goal, now);
    // A cancelled commission can release the last public units of
    // the seller's own project. Do not reoffer them to a new buyer.
    if !trip.claims.is_empty() {
        l.suppliers.materials.reconcile(&mut l.bots, &l.by_id);
    }
    if let Err(cause) = result {
        *l.work
            .craft_exit_reasons
            .entry(cause.to_owned())
            .or_default() += 1;
        l.work.craft_misses += 1;
    }
    if l.bots[idx].errand.is_none() {
        leave_shop(&mut l.bots[idx], now);
    }
    if result.is_ok() {
        l.link_snapshot(l.bots[idx].id);
    }
}

fn settle(
    world: &LoadedWorldData,
    l: &mut LivingWorld,
    idx: usize,
    mut t: Ticket,
    goal: Point,
    now: i64,
) -> Result<(), &'static str> {
    let b = &l.bots[idx];
    if !near(b, goal) {
        return Err("not at counter");
    }
    if !eligible(b)
        || t.legs == 0
        || t.remaining < 0
        || l.suppliers
            .orders
            .catalog
            .recipes
            .get(&t.goal)
            .is_none_or(|r| r.output != t.product)
    {
        return Err("order expired");
    }
    if let Task::Convert {
        id,
        count,
        after,
        crystal,
        personal,
    } = t.task
    {
        // The inputs have been paid for. Only the matching durable objects
        // may now be used. A new price would bill that purchase twice.
        crystals::convert(
            world,
            &l.suppliers,
            &mut l.bots[idx],
            &mut l.work,
            id,
            count,
            after,
            crystal,
            personal,
        )
        .ok_or("scrap receipt changed")?;
        t.legs -= 1;
        return Ok(resume_order(world, l, idx, t, now, None));
    }
    let public = matches!(t.task, Task::CrystalLot { .. } | Task::PickUp { .. });
    let (q, funds) = quote(&l.suppliers, world, b, t, public)?;
    {
        let (current, at) = next(&l.suppliers, b, &q).ok_or("counter unavailable")?;
        if current != t.task || at != goal {
            return Err("quote changed");
        }
    }
    t.legs -= 1;
    let (spent, follow) = match t.task {
        Task::CrystalLot {
            owner,
            id,
            price,
            count,
        } => (
            l.trade_crystals(world, idx, id, owner, count, price, now)
                .ok_or("crystal stock changed")?,
            None,
        ),
        Task::PickUp { keeper } => (
            l.collect_materials(world, idx, &q.basket, (keeper, goal), t.remaining, now)
                .ok_or("warehouse stock or capacity")?,
            None,
        ),
        Task::Supplies {
            id,
            npc,
            price,
            count,
        } => {
            let offer = l.suppliers.orders.npc(id).ok_or("supplier gone")?;
            let amount = price.checked_mul(count).ok_or("invalid quantity")?;
            if (npc, price) != (offer.npc, offer.price)
                || amount > funds
                || quantity(world, b, id, price, count) != count
            {
                return Err("shop limit");
            }
            if purchase(world, &mut l.bots[idx], &mut l.work, offer, count) != count {
                return Err("shop rejected");
            }
            l.work.craft_purchases += 1;
            (amount, None)
        }
        Task::Make {
            owner,
            recipe,
            batches,
            fee,
        } => {
            let success = manufacture::make(world, l, idx, owner, recipe, batches, fee, now)
                .ok_or("maker or materials changed")?;
            if recipe == t.goal {
                l.bots[idx].project_status(t.product, if success { "complete" } else { "blocked" });
                if success {
                    l.work.craft_upgrades += 1;
                    let b = &mut l.bots[idx];
                    // A sold or destroyed object cannot later count as worn.
                    b.commissions.retain(|(_, object)| {
                        object.is_none_or(|obj| {
                            b.profile
                                .as_ref()
                                .is_some_and(|p| p.kit.items.iter().any(|row| row.id == obj))
                        })
                    });
                    b.commissions.push((t.product, None));
                }
                return Ok(());
            }
            if !success {
                return Ok(());
            }
            (fee * batches, None)
        }
        task => crystals::buy(world, &l.suppliers, &mut l.bots[idx], &mut l.work, task)
            .ok_or("scrap quote changed")?,
    };
    t.remaining = t.remaining.saturating_sub(spent);
    resume_order(world, l, idx, t, now, follow);
    Ok(())
}
fn resume_order(
    world: &LoadedWorldData,
    l: &mut LivingWorld,
    idx: usize,
    mut t: Ticket,
    now: i64,
    follow: Option<(Task, Point)>,
) {
    let b = &mut l.bots[idx];
    let again = (|| {
        let (task, at, balance, claims) = if let Some((task, at)) = follow {
            (task, at, 0, Vec::new())
        } else {
            let (new, budget) = quote(
                &l.suppliers,
                world,
                b,
                t,
                matches!(t.task, Task::CrystalLot { .. }),
            )?;
            let (task, at) = next(&l.suppliers, b, &new).ok_or("next counter unavailable")?;
            let claims = l
                .suppliers
                .reserve_order(b, &new.basket)
                .ok_or("lots unavailable")?;
            (task, at, budget - new.total, claims)
        };
        t.task = task;
        launch(&mut l.suppliers, b, t, at, now, balance, claims)
            .then_some(())
            .ok_or("travel or fare")
    })();
    if let Err(reason) = again {
        *l.work
            .craft_exit_reasons
            .entry(reason.to_owned())
            .or_default() += 1;
        l.work.craft_interruptions += 1;
    }
}

#[cfg(test)]
mod tests;
