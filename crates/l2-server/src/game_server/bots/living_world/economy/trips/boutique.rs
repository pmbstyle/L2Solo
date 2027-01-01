//! Persist the quoted product and the current leg in the standard town errand.
//! A receipt creates real object ids. Never crystallize an uncommitted copy.
use super::super::luxury::{CRYSTAL_D, Order, Plan, Stage};
use super::*;

pub(super) fn visit(
    world: &LoadedWorldData,
    shops: &mut Suppliers,
    b: &mut BotState,
    work: &mut BotWork,
    now: i64,
) -> bool {
    if b.material_team() {
        return false;
    }
    if soul::visit(world, shops, b, work, now) {
        return true;
    }
    let Some(plan) = luxury::plan(world, shops, b) else {
        return orders::visit(world, shops, b, work, now);
    };
    let first_pair = plan.order.forge
        && b.profile.as_ref().is_some_and(|p| p.ammo.rank == "d")
        && world
            .static_world
            .get_item_meta(plan.order.target)
            .is_some_and(|m| m.rank.eq_ignore_ascii_case("c"));
    if !first_pair && !wishes::competes(world, shops, b, plan.order.target, plan.spend) {
        return false;
    }
    let forge = plan.order.forge;
    if !start(b, plan, now) {
        return false;
    }
    if forge {
        work.dual_trips += 1;
    } else {
        work.luxury_trips += 1;
    }
    true
}

pub(super) fn start(b: &mut BotState, plan: Plan, now: i64) -> bool {
    depart(
        b,
        plan.at,
        Some(Seller::Luxury { order: plan.order }),
        plan.route,
        now,
    )
}

fn walk(b: &mut BotState, at: Point, order: Order, now: i64) -> bool {
    let route = Route {
        via: None,
        duration: routes::run(b, here(b), at).max(1000),
    };
    depart(b, at, Some(Seller::Luxury { order }), route, now)
}

pub(super) fn arrive(
    world: &LoadedWorldData,
    l: &mut LivingWorld,
    idx: usize,
    order: Order,
    now: i64,
) {
    let id = l.bots[idx].id;
    if (order.trade.is_some() || order.worn.is_some())
        && (l.is_trading(id)
            || l.changing_kit(id)
            || l.bot_visibility.is_retaliating(id)
            || l.bot_visibility.is_pve_active(id))
    {
        return;
    }
    let b = &mut l.bots[idx];
    let pending = match order.stage {
        Stage::Recycle { id, .. } => b.bag.amount(id) > 0,
        Stage::Forge => b.bag.edits.iter().any(|e| !e.stackable && e.amount > 0),
        _ => false,
    };
    if pending
        && b.errand
            .as_ref()
            .is_some_and(|e| now <= e.due.saturating_add(120_000))
    {
        // The targeted save is already queued by the purchase.
        return;
    }
    b.errand = None;
    let result = settle(world, &l.suppliers, b, &mut l.work, order, now);
    if result.is_none() {
        if order.forge {
            l.work.dual_misses += 1;
        } else {
            l.work.luxury_misses += 1;
        }
    }
    if b.errand.is_none() {
        leave_shop(b, now);
    }
    if result.is_some() {
        if (order.trade.is_some() && matches!(order.stage, Stage::Exchange))
            || (order.worn.is_some() && matches!(order.stage, Stage::Forge))
        {
            crate::game_server::bots::buffs::recompute_visible(b, world, &mut l.bot_visibility);
            b.risk.forget("gear_changed");
        }
        l.link_snapshot(id);
    }
}

fn settle(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &mut BotState,
    work: &mut BotWork,
    mut order: Order,
    now: i64,
) -> Option<()> {
    let booth = &shops.boutique;
    let batch = if order.forge {
        Some(shops.forges.autonomous(b, booth, order)?)
    } else {
        None
    };
    let product = match batch {
        Some(q) if q.matches(order) => q.quote,
        Some(_) => return None,
        None => booth.product(order)?,
    };
    let fit = gear::Fitting::new(world, b)?;
    if b.level < 40
        || b.dead
        || is_seated_bot(b)
        || b.observing_raid.is_some()
        || fit.gain(product.id).is_none()
    {
        return None;
    }
    let trade = if let Some(expected) = order.trade {
        if order.forge || l2_world_data::restart::closes_towns(b.karma) {
            return None;
        }
        let quote = luxury::trade_in::quote(world, shops, b, &fit, product.id)?;
        if quote.trade != expected {
            return None;
        }
        Some(quote)
    } else {
        None
    };
    if let Some(q) = batch {
        match order.stage {
            Stage::Forge => return blades::combine(world, b, work, q, order),
            Stage::Blades | Stage::Exchange => {
                return blades::acquire(world, shops, b, work, q, order, now);
            }
            _ if q.source != super::super::blades::Source::Luxury => return None,
            _ => {}
        }
    }
    let held = b.spare(CRYSTAL_D);
    let missing = product.cost - held - trade.as_ref().map_or(0, |q| q.net);
    match order.stage {
        Stage::Blades | Stage::Forge => return None,
        Stage::Appraise => {
            if trade?.trade.personal || !near(b, booth.station?) || missing > 0 {
                return None;
            }
            order.stage = Stage::Exchange;
            walk(b, product.at, order, now);
        }
        Stage::Buy {
            id,
            vendor,
            price,
            count,
        } => {
            let input = booth.material(id)?;
            let q = input.offer;
            let personal = production::can_recycle(b, CRYSTAL_D);
            let next = if personal { here(b) } else { booth.station? };
            let net = input.net(personal);
            let total = price.checked_mul(count)?;
            if !near(b, q.at)
                || (vendor, price) != (q.npc, q.price)
                || !(1..=16).contains(&count)
                || missing <= 0
                || count != (missing + net - 1) / net
                || total > gear::budget(shops, b)?
                || quantity(world, b, id, price, count) != count
            {
                return None;
            }
            let after = b
                .profile
                .as_ref()?
                .kit
                .items
                .iter()
                .filter(|i| i.self_id == id)
                .map(|i| i.id)
                .max()
                .unwrap_or(0);
            if purchase(world, b, work, q, count) != count {
                return None;
            }
            work.luxury_purchases += count as u64;
            work.luxury_spent += total as u64;
            order.stage = Stage::Recycle {
                id,
                count,
                after,
                personal,
            };
            walk(b, next, order, now);
        }
        Stage::Recycle {
            id,
            count,
            after,
            personal,
        } => {
            let input = booth.material(id)?;
            if trade.as_ref().is_some_and(|q| q.trade.personal != personal)
                || missing <= 0
                || count.checked_mul(input.net(personal))? < missing
            {
                return None;
            }
            orders::crystals::convert(
                world, shops, b, work, id, count, after, CRYSTAL_D, personal,
            )?;
            // The last material is indivisible. If it already paid the
            // full price, keep the equipped item and use ordinary exchange.
            if b.spare(CRYSTAL_D) >= product.cost {
                order.trade = None;
            }
            order.stage = Stage::Exchange;
            walk(b, product.at, order, now);
        }
        Stage::Exchange => {
            if !near(b, product.at) {
                return None;
            }
            if let Some(quote) = trade {
                quote.exchange(world, b, work, product)?;
            } else {
                let mut debit = Bag::default();
                if !debit.spend(b, CRYSTAL_D, product.cost)
                    || !b.can_receive(world, product.id, 1, false)
                {
                    return None;
                }
                b.spend_bag(debit);
                consignment::receive(world, b, product.id, 1);
            }
            work.luxury_exchanges += 1;
            work.luxury_paid += product.cost as u64;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests;
