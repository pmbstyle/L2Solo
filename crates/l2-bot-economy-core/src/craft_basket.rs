//! Turn an equipment recipe into an affordable list of inputs and a sequence
//! of workshop visits. Counts are physical units. Each source is used at most
//! once, even when several branches require the same material.
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
pub struct Recipe {
    pub id: i32,
    pub output: u32,
    pub units: i64,
    pub inputs: Vec<(u32, i64)>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Stock {
    pub bag: i64,
    pub warehouse: i64,
    /// Public ask (units, price). A stale or already claimed lot is unavailable.
    pub advertised: Option<(i64, i64)>,
    pub npc: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Work {
    pub recipe: i32,
    pub batches: i64,
    pub fee: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Basket {
    pub withdraw: BTreeMap<u32, i64>,
    pub buy: BTreeMap<u32, i64>,
    pub shop: BTreeMap<u32, i64>,
    pub make: Vec<Work>,
    /// D and C crystals still to be prepared from actual equipment.
    pub crystals: [i64; 2],
    pub price: i64,
}

#[derive(Default)]
pub struct Catalog {
    pub recipes: HashMap<i32, Recipe>,
    /// Only guaranteed material recipes may be intermediate steps.
    pub components: HashMap<u32, i32>,
}

impl Catalog {
    /// A partial or unfunded plan is not a purchase authorization.
    pub fn price(
        &self,
        goal: i32,
        budget: i64,
        stock: impl Fn(u32) -> Stock,
        fee: impl Fn(i32) -> Option<i64>,
    ) -> Option<Basket> {
        if budget < 0 {
            return None;
        }
        let mut planner = Planner {
            catalog: self,
            budget,
            stock,
            fee,
            remaining: HashMap::new(),
            stack: Vec::new(),
            visits: 0,
            result: Basket::default(),
        };
        planner.make(goal, 1)?;
        Some(planner.result)
    }
}

struct Planner<'a, S, F> {
    catalog: &'a Catalog,
    budget: i64,
    stock: S,
    fee: F,
    remaining: HashMap<u32, Stock>,
    stack: Vec<i32>,
    visits: usize,
    result: Basket,
}

fn take(from: &mut i64, need: &mut i64) -> i64 {
    let n = (*need).min((*from).max(0));
    *from -= n;
    *need -= n;
    n
}

impl<S: Fn(u32) -> Stock, F: Fn(i32) -> Option<i64>> Planner<'_, S, F> {
    fn charge(&mut self, price: i64, units: i64) -> Option<()> {
        if price < 0 || units <= 0 {
            return None;
        }
        self.result.price = self.result.price.checked_add(price.checked_mul(units)?)?;
        (self.result.price <= self.budget).then_some(())
    }

    fn make(&mut self, id: i32, batches: i64) -> Option<()> {
        if self.stack.len() >= 12 || self.stack.contains(&id) || self.visits >= 96 || batches > 4096
        {
            return None;
        }
        self.visits += 1;
        let r = self.catalog.recipes.get(&id)?;
        if r.output == 0 || r.units <= 0 || r.inputs.is_empty() {
            return None;
        }
        let fee = (self.fee)(id)?;
        self.charge(fee, batches)?;
        self.stack.push(id);
        for &(item, n) in &r.inputs {
            self.gather(item, n.checked_mul(batches)?)?;
        }
        self.stack.pop();
        if let Some(prev) = self.result.make.last_mut()
            && prev.recipe == id
        {
            prev.batches = prev.batches.checked_add(batches)?;
        } else {
            self.result.make.push(Work {
                recipe: id,
                batches,
                fee,
            });
        }
        Some(())
    }

    fn gather(&mut self, id: u32, mut n: i64) -> Option<()> {
        if n <= 0 || matches!(id, 0 | 57) || n > i64::from(i32::MAX) {
            return None;
        }
        let src = self.remaining.entry(id).or_insert_with(|| (self.stock)(id));
        take(&mut src.bag, &mut n);
        let saved = take(&mut src.warehouse, &mut n);
        if saved > 0 {
            *self.result.withdraw.entry(id).or_default() += saved;
        }
        let shop = src.npc.filter(|p| *p > 0);
        if let Some((amount, price)) = &mut src.advertised
            && *price > 0
            && shop.is_none_or(|p| *price <= p)
        {
            let got = take(amount, &mut n);
            let pay = *price;
            if got > 0 {
                self.charge(pay, got)?;
                *self.result.buy.entry(id).or_default() += got;
            }
        }
        if n == 0 {
            return Some(());
        }
        if let Some(price) = shop {
            self.charge(price, n)?;
            *self.result.shop.entry(id).or_default() += n;
            return Some(());
        }
        if matches!(id, 1458 | 1459) {
            let owed = &mut self.result.crystals[(id - 1458) as usize];
            *owed = owed.checked_add(n)?;
            return Some(());
        }
        let recipe = *self.catalog.components.get(&id)?;
        let row = self.catalog.recipes.get(&recipe)?;
        if row.output != id || row.units < 1 {
            return None;
        }
        let batches = n.checked_add(row.units - 1)? / row.units;
        self.make(recipe, batches)?;
        // The unused portion of a real batch can fund a later sibling.
        let surplus = batches.checked_mul(row.units)?.checked_sub(n)?;
        let stock = self.remaining.get_mut(&id)?;
        stock.bag = stock.bag.checked_add(surplus)?;
        Some(())
    }
}

#[cfg(test)]
mod tests;
