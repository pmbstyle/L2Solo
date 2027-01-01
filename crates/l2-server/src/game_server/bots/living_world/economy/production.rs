//! Manufacture from owned inputs precedes the city's consignment fallback.
//! One datapack pass builds the recipe and recycling tables. Each maker has
//! a real recipe book, a purse, a bag and the MP shared with player orders.
use super::*;
use crate::game_server::shop::sell_unit_price;
use l2_bot_economy_core::merchant_stock as stock;
use l2_items_core::{enchant_rules, store_craft};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Input {
    #[default]
    Material,
    Learn(i32),
    Recycle(u32),
    Ore,
}

#[derive(Clone, Copy, Debug)]
struct Pattern {
    recipe: i32,
    scroll: u32,
    rank: i32,
    id: u32,
    units: i64,
    mp: i64,
    ore: u32,
    needed: i64,
    crystal: u32,
    charge: i64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Scrap {
    pub crystal: u32,
    pub yield_count: i64,
}

#[derive(Default)]
pub(super) struct Workshop {
    patterns: Vec<Pattern>,
    books: HashMap<i64, HashSet<i32>>,
    pub(super) loaded: bool,
    pub(super) cursor: usize,
    pub scrap: HashMap<u32, Scrap>,
}

impl Suppliers {
    pub(in crate::game_server::bots::living_world) fn restore_recipes(&mut self, db: &WorldStore) {
        match db.bot_recipe_books() {
            Ok(books) => {
                self.production.books = books;
                self.production.loaded = true;
            }
            Err(err) => eprintln!("[living-world] recipe book restore failed: {err}"),
        }
    }
}

fn recycle_skill(b: &BotState) -> i32 {
    b.profile
        .as_ref()
        .and_then(|p| p.kit.skills.iter().find(|s| s.0 == 248).map(|s| s.1))
        .unwrap_or(0)
}

pub(super) fn can_recycle(b: &BotState, id: u32) -> bool {
    (1458..=1462).contains(&id) && recycle_skill(b) >= id as i32 - 1457
}

impl Workshop {
    pub(super) fn build(world: &LoadedWorldData) -> Self {
        let mut patterns = Vec::new();
        for recipe in world.recipes_by_id.values() {
            let id = recipe.product_id as u32;
            if !stock::is_graded_shot(id)
                || recipe.recipe_type != "dwarven"
                || recipe.success_rate != 100
                || recipe.mp_cost <= 0
                || recipe.materials.len() != 2
                || recipe.recipe_item_id <= 0
                || recipe.level <= 0
                || recipe.product_count <= 0
                || !world.item_wire.get(&id).is_some_and(|q| q.stackable)
            {
                continue;
            }
            let Some(ore) = recipe
                .materials
                .iter()
                .find(|m| matches!(m.self_id, 1785 | 3031) && m.amount > 0)
            else {
                continue;
            };
            let Some(crystal) = recipe
                .materials
                .iter()
                .find(|m| (1458..=1462).contains(&m.self_id) && m.amount > 0)
            else {
                continue;
            };
            patterns.push(Pattern {
                recipe: recipe.recipe_id,
                scroll: recipe.recipe_item_id as u32,
                rank: recipe.level,
                id,
                units: recipe.product_count as i64,
                mp: recipe.mp_cost as i64,
                ore: ore.self_id as u32,
                needed: ore.amount as i64,
                crystal: crystal.self_id as u32,
                charge: crystal.amount as i64,
            });
        }
        patterns.sort_unstable_by_key(|r| r.id);
        let mut scrap = HashMap::new();
        for (&id, w) in &world.item_wire {
            if w.stackable || w.slot == 0 || w.price <= 0. || !gear::validated(world, id) {
                continue;
            }
            let Some(meta) = world.static_world.get_item_meta(id) else {
                continue;
            };
            let weapon = meta.kind.starts_with("Weapon.");
            if !weapon && !meta.kind.starts_with("Armor.") {
                continue;
            }
            let grade = meta.rank.trim().to_ascii_uppercase();
            let Some(crystal) = enchant_rules::crystal_id_for_grade(&grade) else {
                continue;
            };
            let Some(item) = world.static_world.get_item(id) else {
                continue;
            };
            let n = enchant_rules::crystal_count(item.cristals as i32, &grade, weapon, 0);
            if n > 0 && sell_unit_price(world, id) > 0 {
                scrap.insert(
                    id,
                    Scrap {
                        crystal,
                        yield_count: i64::from(n),
                    },
                );
            }
        }
        Self {
            patterns,
            scrap,
            ..Self::default()
        }
    }

    pub(super) fn book(&self, id: i64) -> Option<&HashSet<i32>> {
        self.books.get(&id)
    }

    pub(super) fn registered(&self, member: i64, recipe: i32) -> bool {
        self.books
            .get(&member)
            .is_some_and(|book| book.contains(&recipe))
    }

    pub(super) fn remember(&mut self, member: i64, recipe: i32) {
        self.books.entry(member).or_default().insert(recipe);
    }

    pub(super) fn knows(&self, b: &BotState, r: i32) -> bool {
        self.registered(b.id, r)
            || b.extra_stats
                .get("craftShop")
                .and_then(|s| s.get("entries"))
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|e| e["recipeId"] == r))
    }

    pub(super) fn learn(&mut self, b: &mut BotState, scroll: u32, r: i32) -> bool {
        let Some(row) = self
            .patterns
            .iter()
            .find(|p| p.recipe == r && p.scroll == scroll)
        else {
            return false;
        };
        if !store_craft::evaluate_recipe_scroll_learn(
            self.knows(b, r),
            consignment::craft_level(b),
            row.rank,
            1,
        )
        .is_some_and(|v| v.learnable)
        {
            return false;
        }
        self.remember(b.id, r);
        b.bag.recipes.push(r);
        b.post(situations::Event::RecipeLearned);
        true
    }

    /// Purchase prices include a delivery margin. Check them against the
    /// workshop selling price before circulating demand for either input.
    pub(super) fn needs(
        &self,
        world: &LoadedWorldData,
        b: &BotState,
        targets: &HashMap<u32, f64>,
        town: Option<&Town>,
        ledger: &std::collections::BTreeMap<u32, stock::GnomeStockEntry>,
    ) -> Vec<(u32, i64, i64, Input)> {
        let mut orders = Vec::new();
        let level = consignment::craft_level(b);
        let mut collected = HashSet::new();
        for p in &self.patterns {
            if p.rank > level || targets.get(&p.id).copied().unwrap_or_default() <= 3000. {
                continue;
            }
            let Some(line) = ledger.get(&p.id) else {
                continue;
            };
            let Some(ore) = town.and_then(|t| t.supplies.get(&p.ore)) else {
                continue;
            };
            let price = ore.price * 6 / 5;
            let crystal = sell_unit_price(world, p.crystal) * 6 / 5;
            let cost = p.needed * price + p.charge * crystal;
            if crystal < 1 || cost >= (line.ceiling as i64).saturating_mul(p.units) {
                continue;
            }
            if !self.knows(b, p.recipe) {
                let n = sell_unit_price(world, p.scroll);
                if n > 0 && n < b.adena / 5 {
                    orders.push((p.scroll, 1, n * 6 / 5, Input::Learn(p.recipe)));
                }
                continue;
            }
            // One piece supplies many subsequent batches. Ask for only one
            // at a time, even when several recipes share a grade.
            if b.spare(p.crystal) < p.charge
                && can_recycle(b, p.crystal)
                && collected.insert(p.crystal)
            {
                orders.push((p.crystal, 1, crystal, Input::Recycle(p.crystal)));
            }
            let need = stock::MATERIAL_BID_UNITS as i64 - b.spare(p.ore);
            if need > 0 && collected.insert(p.ore) {
                orders.push((p.ore, need, price, Input::Ore));
            }
        }
        orders
    }

    pub(super) fn make(
        &self,
        world: &LoadedWorldData,
        b: &mut BotState,
        work: &mut BotWork,
        targets: &HashMap<u32, f64>,
        assortment: &[stock::CrafterOffer],
    ) -> Option<u32> {
        if b.dead
            || b.phase != "cold"
            || b.activity != "crafting"
            || !has_open_craft_shop(b)
            || b.afk_shop.is_some()
            || b.mp <= 0.
        {
            return None;
        }
        let rank = consignment::craft_level(b);
        let mut best = None;
        let mut priority = 0;
        for p in &self.patterns {
            if p.rank > rank || b.mp < p.mp as f64 || !self.knows(b, p.recipe) {
                continue;
            }
            let target = *targets.get(&p.id).unwrap_or(&0.) as i64;
            let missing = target - b.spare(p.id);
            if target <= 3000
                || missing < p.units
                || missing <= priority
                || !assortment
                    .iter()
                    .any(|q| q.self_id == p.id && q.ceiling >= 1.)
            {
                continue;
            }
            let batches = 64
                .min(missing / p.units)
                .min(b.mp as i64 / p.mp)
                .min(b.spare(p.ore) / p.needed)
                .min(b.spare(p.crystal) / p.charge);
            if batches <= 0 {
                continue;
            }
            let (_, load, _, capacity) = b.inventory_limits(world)?;
            let delta = world.item_wire[&p.id].mass * p.units as f64
                - world.item_wire[&p.ore].mass * p.needed as f64
                - world.item_wire[&p.crystal].mass * p.charge as f64;
            let n = if delta > 0. {
                batches.min((((capacity * 0.5).ceil() - 1. - load) / delta).floor() as i64)
            } else {
                batches
            };
            if n > 0 && b.can_receive(world, p.id, n * p.units, true) {
                best = Some((p, n));
                priority = missing;
            }
        }
        let (p, n) = best?;
        let cost = n * p.mp;
        let (ok, mp) = store_craft::check_craft_mp(b.mp, cost as f64);
        let mut debit = Bag::default();
        if !ok || !debit.spend(b, p.ore, n * p.needed) || !debit.spend(b, p.crystal, n * p.charge) {
            return None;
        }
        b.mp = mp;
        b.spend_bag(debit);
        consignment::receive(world, b, p.id, n * p.units);
        work.production_batches += n as u64;
        work.shots_made += (n * p.units) as u64;
        work.production_mp += cost as u64;
        Some(p.id)
    }
}
