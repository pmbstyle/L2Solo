//! Price the whole job before departure, including both grades of crystal.
//! A quote is discarded after each delivery. Only real inventory, listings,
//! and public prices can fund the remaining bill.
use super::super::luxury::{CRYSTAL_D, Product, Stage};
use super::*;
const CRYSTAL_C: u32 = CRYSTAL_D + 1;
const MAX_CRYSTAL_INPUTS: i64 = 16;

#[derive(Clone, Copy, Debug)]
pub(in crate::game_server::bots::living_world::economy) enum Funding {
    Scrap(Stage, Point),
    Exchange(Product, i64),
}

pub(in crate::game_server::bots::living_world::economy) struct Quote {
    pub goal: i32,
    pub basket: Basket,
    pub funding: Option<Funding>,
    pub total: i64,
}

fn funds(
    shops: &Suppliers,
    b: &BotState,
    crystals: [i64; 2],
    d_recipe: i64,
    room: i64,
    capacity: f64,
    world: &LoadedWorldData,
) -> Option<(Option<Funding>, i64)> {
    let [d, c] = crystals;
    if c == 0 && d == 0 {
        return Some((None, 0));
    }
    let booth = &shops.boutique;
    let personal = production::can_recycle(b, CRYSTAL_C);
    if c > 0 && !personal && booth.station.is_none() {
        return None;
    }
    let exchange = if c > 0 {
        booth
            .products
            .iter()
            .filter_map(|p| {
                let scrap = shops.production.scrap.get(&p.id)?;
                if scrap.crystal != CRYSTAL_C {
                    return None;
                }
                let net = if personal {
                    scrap.yield_count
                } else {
                    crate::game_server::crystal_station::net(scrap.yield_count)
                };
                if net <= 0 {
                    return None;
                }
                let n = c.checked_add(net - 1)? / net;
                if n > room.min(MAX_CRYSTAL_INPUTS)
                    || world.item_wire.get(&p.id)?.mass * n as f64 > capacity
                {
                    return None;
                }
                Some((p.cost.checked_mul(n)?, n, *p))
            })
            .min_by_key(|(d, n, p)| (*d, *n, p.id))
    } else {
        None
    };
    let mut missing = d;
    if c > 0 {
        let (cost, n, p) = exchange?;
        // Preserve the D component of the recipe when funding C crystals.
        missing = cost
            .checked_add(d_recipe)?
            .saturating_sub(b.spare(CRYSTAL_D));
        if missing <= 0 {
            return Some((Some(Funding::Exchange(p, n)), 0));
        }
    }
    let (stage, price, at) = booth.funding(b, missing, room, capacity)?;
    Some((Some(Funding::Scrap(stage, at)), price))
}

fn stock(shops: &Suppliers, b: &BotState, id: u32, public: bool, product: u32) -> Stock {
    if materials::pledged(&b.extra_stats, id)
        || b.profile.as_ref().is_some_and(|p| {
            p.kit
                .items
                .iter()
                .any(|i| i.self_id == id && i.enchant != 0)
        })
    {
        return Stock::default();
    }
    let (bag, warehouse) = b.project_free(id, product, b.spare(id), shops.materials.held(b, id));
    Stock {
        bag,
        warehouse,
        // New listings must not redirect an order after its customer
        // has already collected the raw ingredients for these components.
        advertised: if public {
            shops
                .materials
                .quote(b.id, id)
                .or_else(|| shops.orders.crystals.quote(b.id, id))
        } else {
            None
        },
        npc: shops.orders.npc(id).map(|q| q.price),
    }
}

impl Directory {
    fn bill(
        &self,
        shops: &Suppliers,
        b: &BotState,
        world: &LoadedWorldData,
        goal: i32,
        funds_left: i64,
        public: bool,
    ) -> Option<Quote> {
        let product = self.catalog.recipes.get(&goal)?.output;
        let basket = self.catalog.price(
            goal,
            funds_left,
            |id| stock(shops, b, id, public, product),
            |recipe| Some(self.maker(b.id, recipe)?.price),
        )?;
        let (slots, load, limit, max) = b.inventory_limits(world)?;
        let mut room = limit as i64 - slots;
        let mut capacity = (max * 0.5).ceil() - 1. - load;
        let mut added = HashSet::new();
        for (&id, &n) in basket
            .withdraw
            .iter()
            .chain(&basket.buy)
            .chain(&basket.shop)
        {
            let w = world.item_wire.get(&id)?;
            if !w.stackable {
                return None;
            }
            if b.spare(id) == 0 && added.insert(id) {
                room -= 1;
            }
            capacity -= w.mass * n as f64;
        }
        if room < 1 || capacity < 0. {
            return None;
        }
        let mut d_recipe = 0i64;
        if basket.crystals[1] > 0 {
            for w in &basket.make {
                for &(i, n) in &self.catalog.recipes[&w.recipe].inputs {
                    if i == CRYSTAL_D {
                        d_recipe = d_recipe.checked_add(n.checked_mul(w.batches)?)?;
                    }
                }
            }
        }
        let (funding, extra) = funds(shops, b, basket.crystals, d_recipe, room, capacity, world)?;
        let total = basket.price.checked_add(extra)?;
        (total <= funds_left).then_some(Quote {
            goal,
            basket,
            funding,
            total,
        })
    }

    pub fn pending(
        &self,
        shops: &Suppliers,
        b: &BotState,
        world: &LoadedWorldData,
        goal: i32,
        funds: i64,
        public: bool,
    ) -> Option<Quote> {
        let target = self.catalog.recipes.get(&goal)?.output;
        gear::Fitting::new(world, b)?.gain(target)?;
        self.bill(shops, b, world, goal, funds, public)
    }

    pub fn choose(
        &self,
        shops: &Suppliers,
        b: &BotState,
        world: &LoadedWorldData,
        funds: i64,
    ) -> Option<Quote> {
        if self.ready.is_empty() {
            return None;
        }
        let fit = gear::Fitting::new(world, b)?;
        let cap = fit.acquisition_cap();
        let mut best = None;
        let mut score = (0, 0., i64::MIN);
        for row in &self.ready {
            if row.priority < score.0 {
                break;
            }
            if row.grade < 1 || row.grade > cap {
                continue;
            }
            if let Some(part) = row.part
                && !self.catalog.components.contains_key(&part)
                && self.npc(part).is_none()
                && shops.materials.quote(b.id, part).is_none()
                && shops.materials.held(b, part) == 0
                && b.spare(part) == 0
            {
                continue;
            }
            let target = self.catalog.recipes[&row.id].output;
            let Some(gain) = fit.gain(target) else {
                continue;
            };
            if (row.priority, gain) < (score.0, score.1) {
                continue;
            }
            let Some(q) = self.bill(shops, b, world, row.id, funds, true) else {
                continue;
            };
            let candidate = (row.priority, gain, -q.total);
            if candidate > score {
                score = candidate;
                best = Some(q);
            }
        }
        best
    }
}
