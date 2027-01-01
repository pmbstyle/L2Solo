//! CompanionDualSwordCrafting. The follower can visit a local keeper,
//! armory and smith. Each step requires a new arrival and a confirmed
//! inventory before the next one. Never dismantle an equipped blade.
use super::*;
use crate::game_server::bots::companions::gifts;
use blades::{Batch, Forges, Recipe, Source};
use luxury::{CRYSTAL_D, Order, Stage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Withdraw([i64; 2]),
    Buy,
    Exchange,
    Forge,
    Wear(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ticket {
    product: u32,
    owned: [i64; 2],
    action: Action,
    cost: i64,
}

fn requested(b: &BotState) -> Option<u32> {
    let plan = b.extra_stats.get("equipmentPlan")?;
    if plan["status"] == "complete" {
        return None;
    }
    let recipe = plan["recipeId"]
        .as_u64()
        .and_then(|n| n.checked_sub(900_000));
    [recipe, plan["combine"]["resultId"].as_u64()]
        .into_iter()
        .flatten()
        .filter_map(|n| u32::try_from(n).ok())
        .find(|&id| l2_items_core::dual_swords::find_by_product(id as i32).is_some())
}

/// A previous visit may have finished the craft before a logout.
/// Complete an imported plan only when the paperdoll actually changed.
pub(super) fn complete(b: &mut BotState, now: i64) {
    let Some(item) = requested(b) else { return };
    if b.profile.as_ref().is_some_and(|p| {
        p.kit
            .items
            .iter()
            .any(|i| i.self_id == item && i.equipped && i.slot == 14)
    }) && let Some(plan) = b
        .extra_stats
        .get_mut("equipmentPlan")
        .and_then(Value::as_object_mut)
    {
        plan.insert("status".into(), json!("complete"));
        plan.insert("reason".into(), json!("dual_sword_equipped"));
        plan.insert("completedAt".into(), json!(now));
    }
}

fn reserved(b: &BotState, need: [u32; 2]) -> [i64; 2] {
    let mut ids = [0; 2];
    if let Some(v) = b.warehouse.as_ref() {
        for (i, &id) in need.iter().enumerate() {
            if id > 0
                && let Some(r) = v.blades.iter().find(|r| r.id == id && r.object != ids[0])
            {
                ids[i] = r.object;
            }
        }
    }
    ids
}

fn next(
    w: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    r: Recipe,
    city: &str,
    cash: i64,
) -> Option<(Ticket, u32, Point)> {
    let (owned, need) = Forges::components(b, r)?;
    let held = reserved(b, need);
    let ticket = |action, cost| Ticket {
        product: r.id,
        owned,
        action,
        cost,
    };
    if need == [0; 2] {
        return Some((ticket(Action::Forge, 0), r.smith, r.at));
    }
    let mass = need
        .iter()
        .filter(|&&id| id > 0)
        .map(|id| w.item_wire[id].mass)
        .sum::<f64>();
    let (slots, load, limit, max) = b.inventory_limits(w)?;
    if load + mass >= max * 0.5
        || slots + need.iter().filter(|&&id| id > 0).count() as i64 > limit as i64
    {
        return None;
    }
    if held != [0; 2] {
        // A withdrawal alone cannot strand one blade if its mate is
        // neither in the bag nor in the vault.
        if (0..2).any(|i| need[i] > 0 && held[i] == 0) {
            return None;
        }
        let (npc, at) = shops.keepers.local(b, |p| town(p) == Some(city))?;
        return Some((ticket(Action::Withdraw(held), 0), npc, at));
    }
    let batch = shops.forges.batch(b, &shops.boutique, r.id)?;
    let q = batch.quote;
    if q.cost <= 0 || town(q.at) != Some(city) {
        return None;
    }
    // A companion does not exchange a player's crystals just because
    // it passed a boutique. Respect the explicit dual target.
    let action = match batch.source {
        Source::Armory if cash >= q.cost => Action::Buy,
        Source::Luxury
            if requested(b) == Some(r.id)
                && b.spare(CRYSTAL_D) >= q.cost
                && gifts::transferable(b, CRYSTAL_D, None) =>
        {
            Action::Exchange
        }
        _ => return None,
    };
    Some((ticket(action, q.cost), q.npc, q.at))
}

pub(super) fn plan(
    w: &LoadedWorldData,
    l: &LivingWorld,
    b: &BotState,
    city: &str,
    basket: &Basket,
) -> Option<(Ticket, u32, Point)> {
    if !basket.can_plan(l, b) || !basket.open(14) {
        return None;
    }
    let fit = gear::Fitting::new(w, b)?;
    let (current, cap) = fit.dual_gap()?;
    let preferred = requested(b).or(basket.forging);
    let budget = l.suppliers.companion_budget(b).unwrap_or(0);
    let mut best = None;
    let mut score = None;
    for &r in &l.suppliers.forges.rows {
        if preferred.is_some_and(|id| id != r.id)
            || (preferred.is_none() && (r.rank > cap || r.rank <= current))
            || town(r.at) != Some(city)
            || r.swords.iter().any(|&id| !gifts::transferable(b, id, None))
            || !gifts::transferable(b, r.id, None)
        {
            continue;
        }
        if preferred == Some(r.id)
            && let Some(copy) = b
                .profile
                .as_ref()?
                .kit
                .items
                .iter()
                .find(|i| i.self_id == r.id && i.id > 0 && i.amount == 1 && !i.equipped)
        {
            return Some((
                Ticket {
                    product: r.id,
                    action: Action::Wear(copy.id),
                    cost: 0,
                    owned: [0; 2],
                },
                r.smith,
                r.at,
            ));
        }
        let Some(gain) = fit.gain(r.id) else { continue };
        let Some(candidate) = next(w, &l.suppliers, b, r, city, budget) else {
            continue;
        };
        let priority = match candidate.0.action {
            Action::Forge | Action::Wear(_) => 3,
            Action::Withdraw(_) => 2,
            Action::Buy => 1,
            Action::Exchange => 0,
        };
        let value = (priority, r.rank, -candidate.0.cost, gain, -(r.id as i64));
        if score.is_none_or(|s| value > s) {
            best = Some(candidate);
            score = Some(value)
        }
    }
    best
}

fn withdraw(w: &LoadedWorldData, b: &mut BotState, ids: [i64; 2]) -> Option<()> {
    let vault = b.warehouse.as_mut()?;
    if !b.bag.blades.is_empty() {
        return None;
    }
    let n = ids.iter().filter(|&&o| o != 0).count();
    if n == 0
        || ids[0] == ids[1]
        || vault.occupied < n
        || ids
            .iter()
            .filter(|&&o| o != 0)
            .any(|o| !vault.blades.iter().any(|q| q.object == *o))
    {
        return None;
    }
    for object in ids.into_iter().filter(|&o| o != 0) {
        let i = vault
            .blades
            .iter()
            .position(|s| s.object == object)
            .expect("selected blade is in the vault");
        let row = vault.blades.remove(i);
        vault.occupied -= 1;
        b.bag.blades.push(row);
    }
    for i in 0..n {
        let id = b.bag.blades[i].id;
        consignment::receive(w, b, id, 1);
    }
    Some(())
}

pub(super) fn perform(
    w: &LoadedWorldData,
    l: &mut LivingWorld,
    slot: usize,
    stop: Counter,
    basket: &mut Basket,
    price: Ticket,
) -> Option<()> {
    let b = &l.bots[slot];
    if plan(w, l, b, stop.town, basket)? != (price, stop.npc, stop.at) {
        return None;
    }
    let b = &mut l.bots[slot];
    let shops = &l.suppliers;
    let work = &mut l.work;
    let target = price.product;
    if let Action::Wear(object) = price.action {
        basket.existing(w, target, object);
        return Some(());
    }
    if let Action::Withdraw(ids) = price.action {
        if !shops.keepers.valid(stop.npc, stop.at) {
            return None;
        }
        withdraw(w, b, ids)?;
        work.vault_visits += 1;
        basket.forging = Some(target);
        return Some(());
    }
    let batch: Batch = shops.forges.batch(b, &shops.boutique, target)?;
    let stage = match price.action {
        Action::Forge => Stage::Forge,
        Action::Buy => Stage::Blades,
        Action::Exchange => Stage::Exchange,
        Action::Withdraw(_) | Action::Wear(_) => return None,
    };
    let order = Order {
        target,
        npc: stop.npc,
        cost: price.cost,
        stage,
        forge: true,
        trade: None,
        worn: None,
    };
    if matches!(stage, Stage::Forge) {
        trips::blades::combine(w, b, work, batch, order)?;
        basket.expect(w, target);
        basket.forging = None;
    } else {
        let money = shops.companion_budget(b).unwrap_or(0);
        trips::blades::fill(w, b, work, batch, order, money)?;
        if matches!(stage, Stage::Blades) {
            for id in batch.need.into_iter().filter(|&id| id > 0) {
                if let Some(q) = shops
                    .local_goods(id)
                    .find(|q| q.npc == stop.npc && q.at == stop.at)
                {
                    if wishes::preferred_item(b) == Some(id) {
                        wishes::paid(b, work, id, q.price)
                    } else {
                        wishes::consume(b, id, q.price)
                    }
                }
            }
        }
        basket.forging = Some(target);
    }
    Some(())
}

#[cfg(test)]
mod tests;
