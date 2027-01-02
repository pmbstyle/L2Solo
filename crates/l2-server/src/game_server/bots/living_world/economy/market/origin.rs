//! Cold-start prices come from the best reachable source at this world's
//! rates. The offline hunt strengths and admission list are immutable.
//! Resolve real drop groups, vendors and recipes just once at world boot.
use super::*;
use l2_bot_economy_core::{
    market_counters::{ItemDescriptor, RecipeDescriptor},
    trade_intent_waiters::{
        CrystalRank, DropGroup, DropItem, FirstPriceCatalog, FirstPriceEngine, FirstPriceItem,
        FirstPriceNpcReward, FirstPriceRates, FirstPriceRecipe, FirstPriceSpot, HuntIncomeEntry,
        RecipeMaterial, SpotNpcEntry, SpotRoleStats,
    },
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Profile {
    scale: f64,
    income: Vec<(f64, f64)>,
}

type Strength = Option<(u32, f64)>;
#[derive(Deserialize)]
struct Habitat(String, f64, Vec<(u32, f64)>, Strength, Strength);
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tables {
    all: Vec<u32>,
    craft_ids: Vec<i32>,
    unlisted_products: HashSet<u32>,
    crafters: Vec<(u32, u32, f64)>,
    rows: Vec<Habitat>,
    profiles: Vec<Profile>,
}

#[derive(Default)]
pub(super) struct Origins {
    pub(super) prices: HashMap<u32, f64>,
    pub(super) sources: HashSet<u32>,
    pub(super) unlisted_products: HashSet<u32>,
}

fn tables() -> Tables {
    serde_json::from_str(include_str!("origin.json")).expect("compiled JS acquisition data")
}

fn classify(world: &LoadedWorldData, counters: &mut MarketCountersEngine, unlisted: &HashSet<u32>) {
    let items: Vec<_> = world
        .item_wire
        .iter()
        // Recipes whose product is absent from the JS item index have
        // no grade, even when the additional Rust templates name one.
        .filter(|(id, _)| !unlisted.contains(*id))
        .map(|(&id, w)| {
            let meta = world.static_world.get_item_meta(id);
            ItemDescriptor {
                self_id: id,
                name: w.name.clone(),
                kind: meta.map_or("", |m| m.kind.as_str()).into(),
                has_slot: w.slot > 0,
                rank: meta.map(|m| m.rank.clone()),
            }
        })
        .collect();
    let mut recipes: Vec<_> = world
        .recipes_by_id
        .values()
        .filter(|r| r.recipe_item_id > 0)
        .map(|r| RecipeDescriptor {
            recipe_item_id: r.recipe_item_id as u32,
            product_id: r.product_id as u32,
            material_ids: r.materials.iter().map(|m| m.self_id as u32).collect(),
        })
        .collect();
    recipes.sort_unstable_by_key(|r| (r.recipe_item_id, r.product_id));
    counters.set_catalog(&items, &recipes);
}

fn drops(rows: &[l2_world_data::DropGroup]) -> Vec<DropGroup> {
    rows.iter()
        .map(|r| DropGroup {
            overall: r.overall,
            epic: r.epic,
            has_adena: r.has_adena,
            items: r
                .items
                .iter()
                .map(|i| DropItem {
                    self_id: i.item_id,
                    chance: i.chance,
                    min: i.min.into(),
                    max: i.max.into(),
                })
                .collect(),
        })
        .collect()
}

fn catalog(
    world: &LoadedWorldData,
    rates: RateProfile,
    s: &Suppliers,
    counters: &mut MarketCountersEngine,
) -> (FirstPriceCatalog, HashSet<u32>) {
    let table = tables();
    classify(world, counters, &table.unlisted_products);
    let mut c = FirstPriceCatalog {
        rates: FirstPriceRates {
            drop: rates.drop,
            spoil: rates.spoil,
            adena: rates.adena,
            epic_drop: rates.epic_drop,
            shop_multiplier: rates.drop,
        },
        spot_roles: vec!["ordinary".into()],
        ..Default::default()
    };
    for id in table.all {
        let Some(w) = world.item_wire.get(&id) else {
            continue;
        };
        let rank = world
            .static_world
            .get_item_meta(id)
            .and_then(|m| CrystalRank::from_str_lossy(&m.rank));
        let npc = s.workshops.catalog.npc_price_of(id);
        if npc.is_finite() {
            c.npc_sell_prices.insert(id, npc);
        }
        c.item_order.push(id);
        c.items.insert(
            id,
            FirstPriceItem {
                self_id: id,
                base_price: w.price,
                has_source: true,
                is_no_grade_shot: counters.counter_of(id).as_str() == "shot none",
                crystals: world.static_world.get_item(id).map_or(0, |i| i.cristals),
                crystal_rank: rank,
            },
        );
    }
    for recipe in table.craft_ids {
        let Some(r) = world.recipes_by_id.get(&recipe) else {
            continue;
        };
        c.recipes.insert(
            r.product_id as u32,
            FirstPriceRecipe {
                recipe_id: r.recipe_id as u32,
                product_id: r.product_id as u32,
                product_count: r.product_count.max(1) as u32,
                level: r.level.max(1) as u32,
                mp_cost: r.mp_cost.into(),
                allowed: true,
                materials: r
                    .materials
                    .iter()
                    .map(|m| RecipeMaterial {
                        self_id: m.self_id as u32,
                        amount: m.amount.into(),
                    })
                    .collect(),
            },
        );
    }
    for (skill, level, mp) in table.crafters {
        c.crafter_levels.insert(skill, level);
        c.crafter_mp_rates.insert(level, mp);
    }
    // At non-preset rates interpolate the income observations. Individual
    // chances, deep-blue and item yields still use the exact world profile.
    let lo = table
        .profiles
        .iter()
        .rev()
        .find(|p| p.scale <= rates.drop)
        .unwrap_or(&table.profiles[0]);
    let hi = table
        .profiles
        .iter()
        .find(|p| p.scale >= rates.drop)
        .unwrap_or(lo);
    let factor = if lo.scale == hi.scale {
        0.
    } else {
        (rates.drop - lo.scale) / (hi.scale - lo.scale)
    };
    for (index, (&(h, k), &(h2, k2))) in lo.income.iter().zip(&hi.income).enumerate() {
        c.hunt_incomes.insert(
            index as u32 + 1,
            HuntIncomeEntry {
                shot_key: 1,
                shots_cost: 0.,
                potions_cost: 0.,
                per_hour: h + (h2 - h) * factor,
                per_kill: k + (k2 - k) * factor,
            },
        );
    }
    let npcs = &world.npc_templates;
    let mut ids: Vec<_> = npcs.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let Some(r) = world.static_world.get_reward(id) else {
            continue;
        };
        let n = &npcs[&id];
        c.npc_rewards.push(FirstPriceNpcReward {
            self_id: id,
            name: r.name_lower.clone(),
            npc_level: n.level.into(),
            protected_raid: n.raid_boss || n.kind.contains("Boss"),
            drops: drops(&r.rewards),
            spoils: drops(&r.spoils),
        });
    }
    for Habitat(id, avg_level, entries, ordinary, spoil) in table.rows {
        for (role, strength) in [("ordinary", ordinary), ("spoiler", spoil)] {
            if let Some((reference_level, kills_per_hour)) = strength {
                c.spot_role_kills.insert(
                    (id.clone(), role.to_owned()),
                    SpotRoleStats {
                        reference_level,
                        kills_per_hour,
                    },
                );
            }
        }
        let npc_entries = entries
            .into_iter()
            .map(|(self_id, count)| SpotNpcEntry {
                self_id,
                count,
                name: world
                    .static_world
                    .get_reward(self_id)
                    .map_or_else(String::new, |r| r.name_lower.clone()),
            })
            .collect();
        c.spots.push(FirstPriceSpot {
            id,
            avg_level,
            raid_boss: false,
            npc_entries,
        });
    }
    (c, table.unlisted_products)
}

impl Origins {
    pub(super) fn build(
        world: &LoadedWorldData,
        rates: RateProfile,
        s: &Suppliers,
        counters: &mut MarketCountersEngine,
    ) -> Self {
        let (c, unlisted_products) = catalog(world, rates, s, counters);
        let ids = c.item_order.clone();
        let mut engine = FirstPriceEngine::with_catalog(c);
        let prices = ids
            .iter()
            .copied()
            .filter_map(|id| Some((id, engine.cached_first_price(id)?)))
            .collect();
        Self {
            prices,
            sources: ids.into_iter().collect(),
            unlisted_products,
        }
    }
}

#[cfg(test)]
mod tests;
