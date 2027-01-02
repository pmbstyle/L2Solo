//! A directory of actual manufacture counters. Both hot and cold customers
//! see the validated C4 listing. A quote is a plan, never a stock reservation.
use super::*;
use crate::game_server::bots::workshop;
use l2_bot_economy_core::craft_basket::{Basket, Catalog, Recipe, Stock};
use l2_bot_ops_core::bot_roles;
use l2_items_core::store_craft::strip_recipe_scroll_material;
use std::collections::BTreeMap;

mod crystal_stock;
mod focus;
pub(in crate::game_server::bots::living_world) use focus::Project;
mod reservations;
pub(super) use reservations::{Claim, Holds};
mod quotes;
pub(super) use quotes::{Funding, Quote};

#[derive(Default)]
pub(super) struct Directory {
    pub catalog: Catalog,
    pub crystals: crystal_stock::Exchange,
    npc: HashMap<u32, Offer>,
    counters: HashMap<i32, Vec<Maker>>,
    discounts: HashMap<(i64, i64), f64>,
    goals: Vec<Goal>,
    ready: Vec<Goal>,
    pub quoted_at: i64,
}
#[derive(Clone, Copy)]
struct Goal {
    id: i32,
    priority: u8,
    grade: i32,
    part: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Maker {
    pub owner: i64,
    pub at: Point,
    pub price: i64,
    pub capacity: i64,
}
pub(super) fn discount(seller: &BotState, buyer: &BotState, now: i64) -> f64 {
    if seller.clan_id == 0 || buyer.clan_id != seller.clan_id {
        return 0.;
    }
    let empathy = seller.persona.map_or_else(
        || {
            seller
                .extra_stats
                .get("persona")
                .and_then(|v| v["traits"]["empathy"].as_f64())
                .unwrap_or(0.)
        },
        |v| v.traits.empathy,
    );
    let trust = seller.friendship(buyer.id, now).0;
    empathy.clamp(0., 1.) * ((trust + 100.) / 200.).clamp(0., 1.)
}

/// A separate bill is needed only if this recipe actually lists its scroll.
/// Negative keys are internal. On the wire and in the book the id is positive.
pub(super) fn key(r: &l2_items_core::recipe_items::RecipeEntry, station: bool) -> i32 {
    if !station && r.recipe_item_id > 0 && r.materials.iter().any(|v| v.self_id == r.recipe_item_id)
    {
        -r.recipe_id
    } else {
        r.recipe_id
    }
}

impl Directory {
    pub fn build(world: &LoadedWorldData) -> Self {
        let mut out = Self {
            crystals: crystal_stock::Exchange::build(world),
            ..Default::default()
        };
        for r in world.recipes_by_id.values() {
            if r.recipe_id <= 0
                || r.recipe_type != "dwarven"
                || r.product_id <= 0
                || r.product_count <= 0
                || !(1..=100).contains(&r.success_rate)
                || r.level < 1
                || r.mp_cost < 0
            {
                continue;
            }
            let product = r.product_id as u32;
            let Some(w) = world.item_wire.get(&product) else {
                continue;
            };
            let Some(meta) = world.static_world.get_item_meta(product) else {
                continue;
            };
            let gear = !w.stackable
                && w.slot != 0
                && r.product_count == 1
                && gear::validated(world, product);
            if !gear && !(meta.kind == "Other.Material" && r.success_rate == 100) {
                continue;
            }
            let mut input = BTreeMap::<u32, i64>::new();
            if r.materials.iter().any(|m| {
                m.self_id < 1
                    || m.self_id == 57
                    || m.amount <= 0
                    || !world.item_wire.contains_key(&(m.self_id as u32))
                    || world
                        .static_world
                        .get_item(m.self_id as u32)
                        .is_none_or(|i| i.is_quest())
            }) {
                continue;
            }
            for m in &r.materials {
                *input.entry(m.self_id as u32).or_default() += i64::from(m.amount);
            }
            let raw = input.into_iter().collect::<Vec<_>>();
            let station = strip_recipe_scroll_material(r.recipe_item_id as u32, &raw);
            if station.is_empty() {
                continue;
            }
            for (id, inputs) in [(r.recipe_id, station), (key(r, false), raw)] {
                if out.catalog.recipes.contains_key(&id) {
                    continue;
                }
                if gear {
                    let priority = gear::priority(w.slot as i32);
                    let grade = bot_roles::rank_index(shots::normalize_rank(&meta.rank));
                    // Most weapons require a unique key material, which is
                    // cheap to reject before pricing the common subrecipes.
                    // The bill is sorted by item id. The recipe itself
                    // lists its unique part ahead of common components.
                    let part = r.materials.iter().map(|m| m.self_id as u32).find(|&i| {
                        i != r.recipe_item_id as u32
                            && !CRYSTAL_IDS.contains(&i)
                            && !matches!(i, 2130..=2134)
                    });
                    out.goals.push(Goal {
                        id,
                        priority,
                        grade,
                        part,
                    });
                } else if id > 0 {
                    out.catalog
                        .components
                        .entry(product)
                        .and_modify(|v| *v = (*v).min(id))
                        .or_insert(id);
                }
                out.catalog.recipes.insert(
                    id,
                    Recipe {
                        id,
                        output: product,
                        units: i64::from(r.product_count),
                        inputs,
                    },
                );
            }
        }
        out.goals.sort_by_key(|g| {
            (
                std::cmp::Reverse(g.priority),
                std::cmp::Reverse(g.grade),
                g.id,
            )
        });
        out
    }
    pub fn insert_shop(&mut self, world: &LoadedWorldData, q: Offer, town: &str) {
        if !world.item_wire.get(&q.id).is_some_and(|w| w.stackable)
            || !world
                .static_world
                .get_item_meta(q.id)
                .is_some_and(|v| v.kind == "Other.Material")
        {
            return;
        }
        let giran = town == "Giran";
        let old = self.npc.entry(q.id).or_insert(q);
        let old_giran = regional_town(old.at.0 as f64, old.at.1 as f64, old.at.2 as f64)
            .town
            .name
            == "Giran";
        if (!giran, q.price, q.npc, q.at) < (!old_giran, old.price, old.npc, old.at) {
            *old = q;
        }
    }
    pub fn npc(&self, id: u32) -> Option<Offer> {
        self.npc.get(&id).copied()
    }
    pub fn update(&mut self, world: &LoadedWorldData, bots: &[BotState], now: i64) {
        self.quoted_at = now;
        self.counters.values_mut().for_each(Vec::clear);
        self.discounts.clear();
        self.ready.clear();
        self.crystals.clear();
        let mut members = None;
        for b in bots {
            if b.activity != "crafting"
                && (!situations::Context::crafts_line(b.class_id) || !workshops::listed(b))
            {
                continue;
            }
            let Some(entries) = workshops::offers(world, b) else {
                continue;
            };
            let station = workshop::station(b);
            if b.activity == "crafting" {
                self.crystals.advertise(b);
            }
            if b.clan_id != 0 {
                // Group customers once, even in a city with many crafters.
                let members = members.get_or_insert_with(|| {
                    let mut groups = HashMap::<i64, Vec<&BotState>>::new();
                    for person in bots.iter().filter(|p| p.clan_id != 0) {
                        groups.entry(person.clan_id).or_default().push(person);
                    }
                    groups
                });
                for &buyer in &members[&b.clan_id] {
                    if b.id != buyer.id {
                        self.discounts
                            .insert((b.id, buyer.id), discount(b, buyer, now));
                    }
                }
            }
            for row in entries {
                let Some(r) = world.recipe_by_id(row.recipe_id) else {
                    continue;
                };
                let id = key(r, station);
                if !self.catalog.recipes.contains_key(&id) {
                    continue;
                }
                let capacity = if workshops::listed(b) {
                    workshops::capacity(b.mp, r.mp_cost)
                } else if station || r.mp_cost == 0 {
                    64
                } else {
                    (b.mp / f64::from(r.mp_cost)).floor() as i64
                };
                if capacity < 1 {
                    continue;
                }
                self.crystals.order(b, &self.catalog.recipes[&id]);
                self.counters.entry(id).or_default().push(Maker {
                    owner: b.id,
                    at: (b.loc_x, b.loc_y, b.loc_z),
                    price: row.price,
                    capacity: capacity.min(64),
                });
            }
        }
        self.ready.extend(
            self.goals
                .iter()
                .copied()
                .filter(|g| self.counters.get(&g.id).is_some_and(|a| !a.is_empty())),
        );
    }
    pub fn maker(&self, buyer: i64, recipe: i32) -> Option<Maker> {
        self.counters
            .get(&recipe)?
            .iter()
            .copied()
            .filter(|m| m.owner != buyer)
            .map(|mut m| {
                if let Some(d) = self.discounts.get(&(m.owner, buyer)) {
                    m.price = (m.price as f64 * (1. - d)).floor() as i64;
                }
                m
            })
            .min_by_key(|m| (m.price, m.owner))
    }
}

#[cfg(test)]
#[test]
fn fast_recipe_filter_uses_the_key_part_not_the_lowest_catalog_id() {
    let (_dir, rt) = crate::game_server::teleport::tests::setup_runtime();
    let directory = Directory::build(&rt.world_data);
    for (recipe, part) in [(392, 4081), (408, 4089), (459, 4114)] {
        let goals = directory.goals.iter().filter(|g| g.id.abs() == recipe);
        assert_eq!(
            goals.map(|g| g.part).collect::<Vec<_>>(),
            [Some(part), Some(part)]
        );
    }
}
