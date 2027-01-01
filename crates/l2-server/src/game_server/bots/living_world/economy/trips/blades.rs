//! Finish a dual-sword order at the quoted counter, then the named smith.
use super::super::{
    blades::{Batch, Source},
    luxury::{CRYSTAL_D, Order, Stage},
};
use super::*;

pub(super) fn acquire(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &mut BotState,
    work: &mut BotWork,
    batch: Batch,
    order: Order,
    now: i64,
) -> Option<()> {
    let route = Route::town(b, here(b), batch.recipe.at, false)?;
    let funds = gear::budget(shops, b)?.saturating_sub(funding::clan_credit(b).ceil() as i64);
    // Only an autonomous purchase at the quoted arms dealer may clear
    // armor. Companion baskets and crystal exchanges do not sell gear.
    if batch.source == Source::Armory
        && matches!(order.stage, Stage::Blades)
        && batch.matches(order)
        && near(b, batch.quote.at)
        && batch.quote.cost <= funds.saturating_sub(route.fee())
    {
        let space = surplus::weapon::Space::new(world, shops, b)?;
        let sales = space.plan(&batch.need)?.to_vec();
        surplus::weapon::sell(b, work, &sales);
    }
    fill(
        world,
        b,
        work,
        batch,
        order,
        funds.saturating_sub(route.fee()),
    )?;
    let next = Order {
        stage: Stage::Forge,
        npc: batch.recipe.smith,
        cost: 0,
        ..order
    };
    depart(
        b,
        batch.recipe.at,
        Some(Seller::Luxury { order: next }),
        route,
        now,
    );
    Some(())
}

pub(in crate::game_server::bots::living_world::economy) fn fill(
    world: &LoadedWorldData,
    b: &mut BotState,
    work: &mut BotWork,
    batch: Batch,
    order: Order,
    funds: i64,
) -> Option<()> {
    let quote = batch.quote;
    if !batch.matches(order) || !near(b, quote.at) || !batch.fits(world, b) {
        return None;
    }
    let n = batch.need.iter().filter(|&&id| id > 0).count() as u64;
    if n == 0 || funds < 0 {
        return None;
    }
    match (batch.source, order.stage) {
        (Source::Armory, Stage::Blades) if quote.cost <= funds && quote.cost <= b.adena => {
            b.adena -= quote.cost;
            work.npc_spent += quote.cost as u64;
            work.npc_purchases += n;
            work.dual_spent += quote.cost as u64;
        }
        (Source::Luxury, Stage::Exchange) => {
            let mut debit = Bag::default();
            if !debit.spend(b, CRYSTAL_D, quote.cost) {
                return None;
            }
            b.spend_bag(debit);
            work.luxury_exchanges += n;
            work.luxury_paid += quote.cost as u64;
        }
        _ => return None,
    }
    for id in batch.need.into_iter().filter(|id| *id > 0) {
        consignment::receive(world, b, id, 1);
    }
    work.dual_blades += n;
    Some(())
}

pub(in crate::game_server::bots::living_world::economy) fn combine(
    world: &LoadedWorldData,
    b: &mut BotState,
    work: &mut BotWork,
    batch: Batch,
    order: Order,
) -> Option<()> {
    let r = batch.recipe;
    if !batch.matches(order)
        || !order.forge
        || !matches!(order.stage, Stage::Forge)
        || batch.source != Source::Bag
        || !near(b, r.at)
        || batch.owned.contains(&0)
        || batch.owned[0] == batch.owned[1]
        || r.swords.iter().any(|&id| b.bag.amount(id) != 0)
    {
        return None;
    }
    let (slots, load, limit, max) = b.inventory_limits(world)?;
    let consumed = r
        .swords
        .iter()
        .map(|id| world.item_wire[id].mass)
        .sum::<f64>();
    if slots - 1 > limit as i64 || load - consumed + world.item_wire[&r.id].mass >= max * 0.5 {
        return None;
    }
    // Both indices come from the current kit, including when a recipe needs
    // two copies of the same blade. Reserve the exact persistent rows.
    let items = &mut b.profile.as_mut()?.kit.items;
    let mut positions = [
        items.iter().position(|i| i.id == batch.owned[0])?,
        items.iter().position(|i| i.id == batch.owned[1])?,
    ];
    if let Some(source) = batch.worn {
        use crate::persistence::{ItemRecord, bot_storage::trade_in::Upgrade};
        use l2_items_core::paperdoll::{SLOT_DUAL, SLOT_SHIELD};
        // Keep the first sword in use until both inputs are present. Persist
        // the swap, shield removal and exact second debit in one checkpoint.
        let mate = positions
            .into_iter()
            .find(|&i| items[i].id != source.object)?;
        let wire = &world.item_wire[&r.id];
        let upgrade = Upgrade {
            source,
            legs: None,
            shield: items
                .iter()
                .find(|i| i.equipped && i.slot == SLOT_SHIELD)
                .map(|i| i.id),
            result: ItemRecord {
                id: source.object,
                self_id: r.id,
                slot: SLOT_DUAL,
                equipped: true,
                name: wire.name.clone(),
                class1: wire.class1,
                class2: wire.class2,
                amount: 1,
                enchant: 0,
            },
        };
        b.bag.take_object(&items.remove(mate));
        upgrade.project(items);
        b.bag.upgrade = Some(Box::new(upgrade));
        work.dual_combinations += 1;
        return Some(());
    }
    positions.sort_unstable();
    for i in positions.into_iter().rev() {
        b.bag.take_object(&items.remove(i));
    }
    consignment::receive(world, b, r.id, 1);
    work.dual_combinations += 1;
    Some(())
}

#[cfg(test)]
mod tests;
