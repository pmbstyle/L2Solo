//! Public surplus left on consignment at a warehouse. A listing belongs
//! to its depositor. The planner sees only advertised quantities. A customer
//! pays the actual owners when collecting materials at a keeper.
use super::*;
use crate::persistence::bot_storage::Transfer;
use l2_bot_economy_core::{
    craft_basket::Basket,
    merchant_stock::{MerchantCatalogEngine, MerchantStoreLineConfig},
};
use std::collections::BTreeMap;

mod projects;
pub(in crate::game_server::bots) use projects::Bill;

const KEY: &str = "nativeMaterialOffers";

/// Stored JS reservations, consigned shot inputs and accepted clan orders
/// take precedence over another sale or an optional personal project.
pub(super) fn pledged(stats: &serde_json::Map<String, Value>, id: u32) -> bool {
    if !stats.contains_key("gnomeStock")
        && !stats.contains_key("clanMaterialDemand")
        && !stats.contains_key("inventory")
    {
        return false;
    }
    let k = id.to_string();
    if stats.get("gnomeStock").is_some_and(|v| v.get(&k).is_some())
        || stats
            .get("clanMaterialDemand")
            .and_then(|v| v.get(&k))
            .and_then(Value::as_f64)
            .is_some_and(|n| n > 0.)
    {
        return true;
    }
    stats
        .get("inventory")
        .and_then(|v| v.get(&k))
        .is_some_and(|r| {
            r["protected"] == true
                || r["assignedClan"] == true
                || r["acceptedCustomer"] == true
                || r["available"] == false
                || ["reservedAmount", "protectedAmount", "starterMobLootAmount"]
                    .iter()
                    .any(|key| r[*key].as_f64().is_some_and(|v| v > 0.))
        })
}

#[derive(Default)]
pub(super) struct Market {
    rows: HashMap<u32, Line>,
    catalog: Option<l2_bot_economy_core::item_disposition::ItemDispositionCatalog>,
    pending: HashSet<(i64, u32)>,
    pub holds: orders::Holds,
}

#[derive(Default)]
struct Line {
    price: i64,
    total: i64,
    owners: BTreeMap<i64, i64>,
}

impl Line {
    fn publish(&mut self, id: i64, n: i64) {
        self.total -= self.owners.remove(&id).unwrap_or(0);
        if n > 0 {
            self.owners.insert(id, n);
            self.total += n;
        }
    }
}

impl Market {
    pub fn build(world: &LoadedWorldData, catalog: &MerchantCatalogEngine) -> Self {
        let mut rows = HashMap::new();
        for r in world
            .recipes_by_id
            .values()
            .filter(|r| r.recipe_type == "dwarven")
        {
            for mat in &r.materials {
                let id = mat.self_id as u32;
                if rows.contains_key(&id)
                    || CRYSTAL_IDS.contains(&id)
                    || SEVEN_SIGNS_CURRENCY_IDS.contains(&id)
                    || matches!(id, 0 | 57 | 1419 | 5789 | 5790 | 5556..=5561)
                {
                    continue;
                }
                let Some(w) = world.item_wire.get(&id) else {
                    continue;
                };
                if !w.stackable
                    || w.price <= 0.
                    || w.class2 == 3
                    || world.static_world.get_item(id).is_none_or(|i| i.is_quest())
                    || !world
                        .static_world
                        .get_item_meta(id)
                        .is_some_and(|m| m.kind == "Other.Material")
                {
                    continue;
                }
                let price = catalog
                    .buy_line_price(&MerchantStoreLineConfig {
                        self_id: id,
                        ..Default::default()
                    })
                    .max((w.price * 0.75).round());
                if price >= 1. && price <= i32::MAX as f64 {
                    rows.insert(
                        id,
                        Line {
                            price: price as i64,
                            ..Default::default()
                        },
                    );
                }
            }
        }
        Self {
            rows,
            catalog: Some(projects::catalog(world)),
            ..Default::default()
        }
    }

    pub fn available(owner: &BotState, id: u32) -> i64 {
        if owner
            .warehouse
            .as_ref()
            .is_some_and(|v| v.split.contains(&id))
            || pledged(&owner.extra_stats, id)
        {
            return 0;
        }
        storage::available(owner, id)
    }

    pub fn restore(&mut self, b: &BotState) {
        let Some(rows) = b.extra_stats.get(KEY).and_then(Value::as_object) else {
            return;
        };
        for (key, amount) in rows {
            let Ok(id) = key.parse::<u32>() else {
                continue;
            };
            if let Some(line) = self.rows.get_mut(&id) {
                let n = amount.as_i64().unwrap_or(0).min(Self::available(b, id));
                if n > 0
                    && b.project_stock
                        .as_ref()
                        .is_some_and(|s| s.share(id).is_some())
                {
                    self.pending.insert((b.id, id));
                } else {
                    line.publish(b.id, n);
                }
            }
        }
    }

    fn post(&mut self, b: &mut BotState, id: u32, units: i64) {
        let Some(line) = self.rows.get_mut(&id) else {
            return;
        };
        line.publish(b.id, units);
        if units > 0 {
            b.extra_stats.entry(KEY).or_insert_with(|| json!({}))[id.to_string()] = json!(units);
        } else if let Some(m) = b.extra_stats.get_mut(KEY).and_then(Value::as_object_mut) {
            m.remove(&id.to_string());
            if m.is_empty() {
                b.extra_stats.remove(KEY);
            }
        }
    }

    /// Never convert pre-existing private storage to public stock on load.
    /// Keep at least one unit and a quarter of each fresh deposit private.
    pub fn consign(&mut self, b: &mut BotState, id: u32, added: i64) {
        if added < 2 {
            return;
        }
        let Some(line) = self.rows.get(&id) else {
            return;
        };
        let was = line.owners.get(&b.id).copied().unwrap_or(0);
        let offer = was
            .saturating_add(added.saturating_mul(3) / 4)
            .min(Self::available(b, id));
        self.protect(b, id, offer);
    }

    pub fn held(&self, b: &BotState, id: u32) -> i64 {
        if self.rows.contains_key(&id) {
            (Self::available(b, id) - self.holds.held(id, b.id)).max(0)
        } else {
            0
        }
    }

    pub fn quote(&self, buyer: i64, id: u32) -> Option<(i64, i64)> {
        let line = self.rows.get(&id)?;
        let listed = line.owners.get(&buyer).copied().unwrap_or(0);
        let units = line.total - listed - (self.holds.total(id) - self.holds.held(id, buyer));
        (units > 0).then_some((units, line.price))
    }

    pub fn claim_personal(
        &self,
        b: &BotState,
        item: u32,
        n: i64,
        claims: &mut Vec<orders::Claim>,
    ) -> Option<()> {
        if n < 1 || self.held(b, item) < n {
            return None;
        }
        // Only the overlap with listed stock can be purchased by a rival.
        let listed = self
            .rows
            .get(&item)?
            .owners
            .get(&b.id)
            .copied()
            .unwrap_or(0);
        let units = (n - (Self::available(b, item) - listed).max(0)).max(0);
        if units > 0 {
            claims.push(orders::Claim {
                item,
                owner: b.id,
                units,
            });
        }
        Some(())
    }

    pub fn claim(
        &self,
        buyer: i64,
        item: u32,
        mut n: i64,
        claims: &mut Vec<orders::Claim>,
    ) -> Option<()> {
        let line = self.rows.get(&item)?;
        for (&owner, &advertised) in &line.owners {
            if owner == buyer {
                continue;
            }
            let units = (advertised - self.holds.held(item, owner)).min(n);
            if units <= 0 {
                continue;
            }
            if claims.len() >= 64 {
                return None;
            }
            claims.push(orders::Claim { item, owner, units });
            n -= units;
            if n == 0 {
                return Some(());
            }
        }
        None
    }

    pub fn reduce(&mut self, b: &mut BotState, id: u32, sold: i64) {
        if let Some(&was) = self.rows.get(&id).and_then(|r| r.owners.get(&b.id)) {
            self.protect(b, id, (was - sold).min(Self::available(b, id)));
        }
    }
}

struct Take {
    owner: usize,
    item: u32,
    count: i64,
    price: i64,
}

impl LivingWorld {
    /// Validate the complete pickup, including mixed sellers and withdrawals,
    /// before touching any row. Re-read the warehouse behind each public lot.
    fn reserve_materials(
        &self,
        world: &LoadedWorldData,
        idx: usize,
        basket: &Basket,
        limit: i64,
    ) -> Option<Vec<Take>> {
        let board = &self.suppliers.materials;
        let b = &self.bots[idx];
        let (mut slots, mut load, capacity, max) = b.inventory_limits(world)?;
        if b.dead
            || b.afk_shop.is_some()
            || b.observing_raid.is_some()
            || b.on_ambition()
            || b.clan_duty()
            || l2_world_data::restart::closes_towns(b.karma)
            || limit < 0
            || (basket.buy.is_empty() && basket.withdraw.is_empty())
        {
            return None;
        }
        let mut cart = Vec::new();
        let mut bill = 0i64;
        let mut payouts = HashMap::<usize, i64>::new();
        for (own, (&id, &count)) in basket
            .withdraw
            .iter()
            .map(|x| (true, x))
            .chain(basket.buy.iter().map(|x| (false, x)))
        {
            if count < 1 || !board.rows.contains_key(&id) || cart.len() >= 64 {
                return None;
            }
            if let Some(&own) = basket.withdraw.get(&id)
                && (own > board.held(b, id) || own < 1)
            {
                return None;
            }
            let total = basket
                .withdraw
                .get(&id)
                .copied()
                .unwrap_or(0)
                .checked_add(basket.buy.get(&id).copied().unwrap_or(0))?;
            if b.spare(id).checked_add(total)? > i64::from(i32::MAX) {
                return None;
            }
            // A withdrawal and a purchase of the same type share one slot.
            if b.spare(id) == 0 && !cart.iter().any(|t: &Take| t.item == id) {
                slots += 1;
            }
            load += world.item_wire.get(&id)?.mass * count as f64;
            if slots > capacity as i64 || load >= max * 0.5 {
                return None;
            }
            if own {
                cart.push(Take {
                    owner: idx,
                    item: id,
                    count,
                    price: 0,
                });
                continue;
            }
            let line = board.rows.get(&id)?;
            let mut left = count;
            for (&seller, &advertised) in &line.owners {
                if seller == b.id {
                    continue;
                }
                let Some(&slot) = self.by_id.get(&seller) else {
                    continue;
                };
                let owner = &self.bots[slot];
                let units = left.min(
                    advertised.min(Market::available(owner, id)) - board.holds.held(id, seller),
                );
                if units <= 0 {
                    continue;
                }
                let cost = units.checked_mul(line.price)?;
                let amount = payouts.entry(slot).or_default();
                *amount = amount.checked_add(cost)?;
                if owner.adena.checked_add(*amount)? > i64::from(i32::MAX) {
                    return None;
                }
                bill = bill.checked_add(cost)?;
                if bill > b.adena || bill > limit || cart.len() >= 64 {
                    return None;
                }
                cart.push(Take {
                    owner: slot,
                    item: id,
                    count: units,
                    price: line.price,
                });
                left -= units;
                if left == 0 {
                    break;
                }
            }
            if left != 0 {
                return None;
            }
        }
        Some(cart)
    }

    pub(super) fn collect_materials(
        &mut self,
        world: &LoadedWorldData,
        idx: usize,
        basket: &Basket,
        keeper: (u32, Point),
        limit: i64,
        now: i64,
    ) -> Option<i64> {
        if !self.suppliers.keepers.valid(keeper.0, keeper.1)
            || !trips::near(self.bots.get(idx)?, keeper.1)
        {
            return None;
        }
        let cart = self.reserve_materials(world, idx, basket, limit)?;
        let mut total = 0;
        for Take {
            owner,
            item,
            count,
            price,
        } in cart
        {
            let pay = count * price;
            let seller = &mut self.bots[owner];
            let vault = seller.warehouse.as_mut().expect("seller has a warehouse");
            let left = vault.stacks[&item] - count;
            if left == 0 {
                vault.stacks.remove(&item);
                vault.occupied -= 1;
            } else {
                vault.stacks.insert(item, left);
            }
            let name = &world.item_wire[&item].name;
            seller.bag.store(Transfer {
                id: item,
                amount: -count,
                name: name.clone(),
            });
            self.suppliers
                .materials
                .reduce(seller, item, if owner == idx { 0 } else { count });
            let source = seller.id;
            seller.adena += pay;
            let seller_name = seller.name.clone();
            let buyer = &mut self.bots[idx];
            buyer.adena -= pay;
            consignment::receive(world, buyer, item, count);
            total += pay;
            if owner == idx {
                self.work.retrieved_materials += count as u64;
            } else {
                let (town, id, nick) = (buyer.town.clone(), buyer.id, buyer.name.clone());
                self.log_trade(
                    now,
                    TradeVenue::Service("material"),
                    item,
                    name.clone(),
                    town,
                    count,
                    price,
                    source,
                    seller_name,
                    id,
                    nick,
                );
                self.link_snapshot(source);
                self.work.material_trades += 1;
                self.work.material_spent += pay as u64;
            }
        }
        self.link_snapshot(self.bots[idx].id);
        Some(total)
    }
}
