//! Buy only the scrap in the funded order. Use object ids beyond the
//! pre-purchase high water mark, never a similar item from the old kit.
use super::super::super::luxury::CRYSTAL_D;
use super::*;
const CRYSTAL_C: u32 = 1459;

pub(super) fn buy(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &mut BotState,
    work: &mut BotWork,
    task: Task,
) -> Option<(i64, Option<(Task, Point)>)> {
    let booth = &shops.boutique;
    let (id, count, crystal) = match task {
        Task::BuyScrap { id, count, .. } => (id, count, CRYSTAL_D),
        Task::Exchange { id, count, .. } => (id, count, CRYSTAL_C),
        _ => return None,
    };
    let personal = production::can_recycle(b, crystal);
    let at = if personal { here(b) } else { booth.station? };
    let after = b
        .profile
        .as_ref()?
        .kit
        .items
        .iter()
        .filter(|item| item.self_id == id)
        .map(|item| item.id)
        .max()
        .unwrap_or(0);
    if !(1..=16).contains(&count)
        || b.bag.amount(id) != 0
        || shops.production.scrap.get(&id)?.crystal != crystal
    {
        return None;
    }
    let paid = match task {
        Task::BuyScrap { vendor, price, .. } => {
            let q = booth.material(id)?.offer;
            if (q.npc, q.price) != (vendor, price)
                || !near(b, q.at)
                || quantity(world, b, id, price, count) != count
            {
                return None;
            }
            let pay = price.checked_mul(count)?;
            if pay > gear::budget(shops, b)? || purchase(world, b, work, q, count) != count {
                return None;
            }
            work.luxury_spent += pay as u64;
            work.luxury_purchases += count as u64;
            pay
        }
        Task::Exchange { npc, cost, .. } => {
            let p = booth
                .products
                .iter()
                .find(|p| (p.id, p.npc, p.cost) == (id, npc, cost))?;
            let n = cost.checked_mul(count)?;
            let mut debit = Bag::default();
            if !near(b, p.at)
                || !debit.spend(b, CRYSTAL_D, n)
                || !b.can_receive(world, id, count, false)
            {
                return None;
            }
            b.spend_bag(debit);
            consignment::receive(world, b, id, count);
            work.luxury_paid += n as u64;
            work.luxury_exchanges += count as u64;
            0
        }
        _ => return None,
    };
    Some((
        paid,
        Some((
            Task::Convert {
                id,
                count,
                after,
                crystal,
                personal,
            },
            at,
        )),
    ))
}

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server::bots::living_world::economy::trips) fn convert(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &mut BotState,
    work: &mut BotWork,
    id: u32,
    count: i64,
    after: i64,
    crystal: u32,
    personal: bool,
) -> Option<i64> {
    let scrap = shops.production.scrap.get(&id)?;
    if !(1..=16).contains(&count)
        || after < 0
        || scrap.crystal != crystal
        || (personal && !production::can_recycle(b, crystal))
        || (!personal && !near(b, shops.boutique.station?))
        || b.bag.amount(id) != 0
    {
        return None;
    }
    let gross = scrap.yield_count;
    let net = if personal {
        gross
    } else {
        crate::game_server::crystal_station::net(gross)
    };
    let amount = count.checked_mul(net)?;
    if !b.can_receive(world, crystal, amount, true) {
        return None;
    }
    let items = &mut b.profile.as_mut()?.kit.items;
    let picks = items
        .iter()
        .enumerate()
        .filter(|(_, i)| {
            i.id > after && i.self_id == id && !i.equipped && i.enchant == 0 && i.amount == 1
        })
        .map(|(n, _)| n)
        .collect::<Vec<_>>();
    if picks.len() != count as usize {
        return None;
    }
    for i in picks.into_iter().rev() {
        b.bag.take_object(&items.remove(i));
    }
    consignment::receive(world, b, crystal, amount);
    work.luxury_crystals += amount as u64;
    work.luxury_fees += (count * (gross - net)) as u64;
    work.recycled_pieces += count as u64;
    work.crystals_made += amount as u64;
    Some(amount)
}
