//! Admission precedes the single C4 success roll. Failure spends the same
//! materials, fee and MP. The maker and customer are checkpointed together.
use super::*;
use crate::game_server::bots::workshop;
use l2_items_core::store_craft::{
    check_craft_mp, check_manufacture_batch, evaluate_craft_success_roll,
};

struct Inputs {
    stacks: Bag,
    objects: Vec<usize>,
}

impl Inputs {
    fn collect(
        world: &LoadedWorldData,
        b: &BotState,
        recipe: &l2_bot_economy_core::craft_basket::Recipe,
        n: i64,
    ) -> Option<Self> {
        let kit = &b.profile.as_ref()?.kit;
        let mut stacks = Bag::default();
        let mut objects = Vec::new();
        for &(item, units) in &recipe.inputs {
            let amount = units.checked_mul(n)?;
            if amount <= 0
                || materials::pledged(&b.extra_stats, item)
                || kit
                    .items
                    .iter()
                    .any(|i| i.self_id == item && i.enchant != 0)
            {
                return None;
            }
            if world.item_wire.get(&item)?.stackable {
                if !stacks.spend(b, item, amount) {
                    return None;
                }
            } else {
                if b.bag.amount(item) != 0 || amount > kit.items.len() as i64 {
                    return None;
                }
                let before = objects.len();
                objects.extend(
                    kit.items
                        .iter()
                        .enumerate()
                        .filter(|(_, i)| {
                            i.self_id == item
                                && !i.equipped
                                && i.enchant == 0
                                && i.amount == 1
                                && i.id > 0
                        })
                        .take(amount as usize)
                        .map(|(idx, _)| idx),
                );
                if objects.len() - before != amount as usize {
                    return None;
                }
            }
        }
        objects.sort_unstable();
        if objects.windows(2).any(|v| v[0] == v[1]) {
            return None;
        }
        Some(Self { stacks, objects })
    }
    fn spend(self, b: &mut BotState) {
        b.spend_bag(self.stacks);
        let items = &mut b.profile.as_mut().expect("bot profile was loaded").kit.items;
        for n in self.objects.into_iter().rev() {
            b.bag.take_object(&items.remove(n));
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn make(
    world: &LoadedWorldData,
    l: &mut LivingWorld,
    idx: usize,
    owner: i64,
    key: i32,
    n: i64,
    price: i64,
    now: i64,
) -> Option<bool> {
    let slot = *l.by_id.get(&owner)?;
    let [buyer, maker] = l.bots.get_disjoint_mut([idx, slot]).ok()?;
    let recipe = world.recipe_by_id(key.checked_abs()?)?;
    let dir = &l.suppliers.orders;
    let actual = workshops::offers(world, maker)?
        .into_iter()
        .find(|r| r.recipe_id == recipe.recipe_id)?;
    let station = workshop::station(maker);
    let unit = actual.price as f64
        * (1. - super::super::super::orders::discount(maker, buyer, dir.quoted_at));
    let (ok, fee) = check_manufacture_batch(price, n);
    let listed = workshops::listed(maker);
    if !ok
        || !(1..=64).contains(&n)
        || (listed
            && (!l.suppliers.production.registered(owner, recipe.recipe_id)
                || buyer.party_id.is_some()
                || buyer.hp <= 0.))
        || price != unit.floor() as i64
        || !eligible(buyer)
        || !near(buyer, here(maker))
        || key != super::super::super::orders::key(recipe, station)
        || (recipe.success_rate < 100 && n != 1)
        || fee > gear::budget(&l.suppliers, buyer)?
        || maker.adena.checked_add(fee)? > i64::from(i32::MAX)
    {
        return None;
    }
    let bill = dir.catalog.recipes.get(&key)?;
    let mp = if station && !listed {
        0.
    } else {
        f64::from(recipe.mp_cost) * n as f64
    };
    let (enough, after) = check_craft_mp(maker.mp, mp);
    let product = bill.output;
    let output = world.item_wire.get(&product)?;
    let quantity = bill.units.checked_mul(n)?;
    if !enough || !buyer.can_receive(world, product, quantity, output.stackable) {
        return None;
    }
    let items = Inputs::collect(world, buyer, bill, n)?;
    let seed = (buyer.id as u64).rotate_left(27)
        ^ (maker.id as u64).rotate_left(13)
        ^ (now as u64)
        ^ (recipe.recipe_id as u64).rotate_left(48);
    let success =
        evaluate_craft_success_roll(recipe.success_rate.into(), (hash64(seed) % 100) as i64)
            .success;
    items.spend(buyer);
    buyer.adena -= fee;
    maker.adena += fee;
    maker.mp = after;
    workshops::paid(maker, recipe.recipe_id, n, fee, now);
    if success {
        consignment::receive(world, buyer, product, quantity);
        l.work.craft_products += quantity as u64;
    } else {
        l.work.craft_failures += 1;
    }
    l.work.craft_jobs += 1;
    l.work.craft_batches += n as u64;
    l.work.craft_fees += fee as u64;
    let (buyer_id, nick, town, name) = (
        buyer.id,
        buyer.name.clone(),
        buyer.town.clone(),
        maker.name.clone(),
    );
    l.log_trade(
        now,
        TradeVenue::Service("commission"),
        product,
        output.name.clone(),
        town,
        n,
        price,
        owner,
        name,
        buyer_id,
        nick,
    );
    l.link_snapshot(owner);
    l.link_snapshot(buyer_id);
    Some(success)
}
