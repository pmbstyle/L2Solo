//! Workers publish recipes from their own books. A customer sees only
//! the workshop listing. Ownership, distance, price and MP are checked
//! again on arrival, including when a listed hunter has moved.
use super::*;
use crate::game_server::{bots::workshop, craft::PlayerManufactureEntry};
use craft::{CraftRecipe, CraftShopState, ListingOutcome, WorkshopEntry, WorkshopListing};
use l2_bot_economy_core::craft_shop_enchant as craft;
use situations::{Context, WORKSHOP};

#[cfg(test)]
mod tests;

const KEY: &str = "workshop";
const LIMIT: usize = 48;
type Prices = HashMap<i32, Vec<(i64, i64)>>;

fn held(b: &BotState) -> Option<WorkshopListing> {
    let shop = b.extra_stats.get(KEY)?;
    let entries = shop
        .get("entries")?
        .as_array()?
        .iter()
        .take(craft::MAX_PUBLIC_RECIPES)
        .filter_map(|v| {
            Some(WorkshopEntry {
                recipe_id: i32::try_from(v["recipeId"].as_i64()?).ok()?,
                price: v["price"].as_i64()?,
                first_price: v["firstPrice"].as_i64().unwrap_or_default(),
                earned: v["earned"].as_f64().unwrap_or_default(),
                fills: v["fills"].as_f64().unwrap_or_default(),
            })
        })
        .collect();
    Some(WorkshopListing {
        title: String::new(),
        town: None,
        loc: None,
        entries,
    })
}

fn publish(b: &mut BotState, entries: Vec<WorkshopEntry>) {
    let entries: Vec<_> = entries
        .into_iter()
        .map(|e| {
            let mut value =
                json!({"recipeId":e.recipe_id,"price":e.price,"firstPrice":e.first_price});
            if e.fills > 0. {
                value["fills"] = Value::from(e.fills as i64);
                value["earned"] = Value::from(e.earned as i64);
            }
            value
        })
        .collect();
    b.extra_stats.insert(
        KEY.into(),
        json!({
            "title":format!("{}'s workshop",b.name),
            "town":b.current_region,
            "loc":{"locX":b.loc_x,"locY":b.loc_y,"locZ":b.loc_z},
            "entries":entries
        }),
    );
}

// The physical station's configured catalogue already went through
// profile_for. Reuse those fees and keep receipts for surviving entries.
pub(super) fn station(b: &mut BotState, lines: &[Value]) {
    let prior = held(b);
    let entries: Vec<_> = lines
        .iter()
        .filter_map(|v| {
            let recipe_id = i32::try_from(v["recipeId"].as_i64()?).ok()?;
            let price = v["price"].as_i64()?;
            let old = prior
                .as_ref()
                .and_then(|p| p.entries.iter().find(|e| e.recipe_id == recipe_id));
            Some(WorkshopEntry {
                recipe_id,
                price,
                first_price: price,
                earned: old.map_or(0., |e| e.earned),
                fills: old.map_or(0., |e| e.fills),
            })
        })
        .collect();
    publish(b, entries);
    b.decisions.mind.clear(WORKSHOP);
}

pub(super) fn book(
    recipes: &[CraftRecipe],
    known: &HashSet<i32>,
    unlisted: &HashSet<u32>,
) -> Vec<Option<CraftRecipe>> {
    // RecipeBookCodec numbers dwarven recipes in ascending id order.
    // Iterate the generally much smaller learned set, then sort.
    let mut ids: Vec<_> = known.iter().copied().collect();
    ids.sort_unstable();
    ids.into_iter()
        .filter_map(|id| {
            let mut r = recipes
                .get(recipes.binary_search_by_key(&id, |r| r.recipe_id).ok()?)?
                .clone();
            if unlisted.contains(&(r.product_id as u32)) {
                r.product_price = 0.;
            }
            Some(Some(r))
        })
        .collect()
}

fn public(b: &BotState) -> bool {
    b.phase == "cold"
        && !b.dead
        && b.hp > 0.
        && b.party_id.is_none()
        && b.errand.is_none()
        && !matches!(
            b.activity.as_str(),
            "dead" | "respawning" | "traveling" | "party_companion" | "siege"
        )
}

pub(super) fn offers(world: &LoadedWorldData, b: &BotState) -> Option<Vec<PlayerManufactureEntry>> {
    if let Some(v) = b.extra_stats.get(KEY) {
        if !public(b) {
            return None;
        }
        return workshop::read_book(world, b, v);
    }
    // Explicit manufacture windows in saves predating worker listings.
    workshop::entries(world, b)
}

pub(super) fn listed(b: &BotState) -> bool {
    b.extra_stats.contains_key(KEY)
}

pub(super) fn capacity(mp: f64, cost: i32) -> i64 {
    let batches = (mp / f64::from(cost.max(1))).floor().clamp(0., 64.) as u32;
    batches.checked_ilog2().map_or(0, |n| 1 << n)
}

fn competing(bots: &[BotState]) -> Prices {
    let mut prices = Prices::new();
    for b in bots {
        if !Context::crafts_line(b.class_id) || !public(b) {
            continue;
        }
        let Some(entries) = b.extra_stats.get(KEY).and_then(|v| v["entries"].as_array()) else {
            continue;
        };
        for e in entries.iter().take(craft::MAX_PUBLIC_RECIPES) {
            if let (Some(id), Some(price)) = (
                e["recipeId"].as_i64().and_then(|k| i32::try_from(k).ok()),
                e["price"].as_i64(),
            ) && (1..=i64::from(i32::MAX)).contains(&price)
            {
                prices.entry(id).or_default().push((b.id, price));
            }
        }
    }
    prices
}

fn decide(s: &Suppliers, missing: &HashSet<u32>, b: &mut BotState, prices: &Prices) -> bool {
    let rank = consignment::craft_level(b);
    if rank <= 0 {
        return false;
    }
    let known = s.production.book(b.id);
    if known.is_none() && !listed(b) {
        return false;
    }
    let recipes = known.map_or_else(Vec::new, |known| book(&s.stations.recipes, known, missing));
    let mut rivals = HashMap::new();
    for r in recipes
        .iter()
        .flatten()
        .filter(|r| r.level <= f64::from(rank))
        .take(craft::MAX_PUBLIC_RECIPES)
    {
        let Some(competing) = prices.get(&r.recipe_id) else {
            continue;
        };
        rivals.insert(
            r.recipe_id,
            competing
                .iter()
                .filter(|(owner, _)| *owner != b.id)
                .map(|(_, fee)| *fee as f64)
                .collect(),
        );
    }
    let state = CraftShopState {
        name: b.name.clone(),
        craft_level: Some(f64::from(rank)),
        workshop: held(b),
        ..Default::default()
    };
    if let ListingOutcome::Updated(answer) =
        craft::listing(&state, &recipes, &[], &rivals, s.stations.adena)
    {
        publish(b, answer.entries);
        return true;
    }
    false
}

impl LivingWorld {
    pub(super) fn review_workshops(&mut self) {
        let mut candidates = Vec::new();
        let mut jobs = 0;
        let total = self.bots.len();
        if total == 0 {
            return;
        }
        let mut cursor = self.suppliers.production.cursor % total;
        for _ in 0..total {
            let at = cursor;
            cursor = (cursor + 1) % total;
            let b = &mut self.bots[at];
            if !Context::crafts_line(b.class_id) {
                continue;
            }
            if b.extra_stats.contains_key("craftStationId") {
                // Register each public recipe once. A pending recipe delta
                // shares the bot's inventory transaction and retry fence.
                if let Some(entries) = b.extra_stats.get(KEY).and_then(|v| v["entries"].as_array())
                {
                    for e in entries {
                        if let Some(id) = e["recipeId"].as_i64().and_then(|v| i32::try_from(v).ok())
                            && !self.suppliers.production.registered(b.id, id)
                        {
                            self.suppliers.production.remember(b.id, id);
                            b.bag.recipes.push(id);
                        }
                    }
                }
                b.decisions.mind.clear(WORKSHOP);
                continue;
            }
            if b.decisions.mind.woken & WORKSHOP == 0 || b.dead {
                continue;
            }
            if !self.suppliers.production.loaded && self.suppliers.production.book(b.id).is_none() {
                b.decided(
                    &mut self.trace,
                    WORKSHOP,
                    "economy",
                    |_| json!({"answer":"no_book"}),
                );
                self.work.workshop_unavailable += 1;
                continue;
            }
            if self.suppliers.production.book(b.id).is_some() || listed(b) {
                candidates.push(at);
                jobs += 1;
            } else {
                b.decided(
                    &mut self.trace,
                    WORKSHOP,
                    "economy",
                    |_| json!({"answer":"0"}),
                );
                self.work.workshop_decisions += 1;
            }
            if jobs >= LIMIT {
                break;
            }
        }
        self.suppliers.production.cursor = cursor;
        if candidates.is_empty() {
            return;
        }
        // All reviewers in this pass see the same fees, excluding themselves.
        let prices = competing(&self.bots);
        for at in candidates {
            let b = &mut self.bots[at];
            self.work.workshop_changes += u64::from(decide(
                &self.suppliers,
                self.board.unlisted_products(),
                b,
                &prices,
            ));
            self.work.workshop_decisions += 1;
            b.decided(&mut self.trace, WORKSHOP, "economy", |b| {
                let count = b
                    .extra_stats
                    .get(KEY)
                    .and_then(|v| v["entries"].as_array())
                    .map_or(0, Vec::len);
                json!({"answer":count.to_string()})
            });
        }
    }
}

// Count paid batches, including a failed roll that consumed inputs.
pub(super) fn paid(b: &mut BotState, recipe: i32, n: i64, fee: i64, now: i64) {
    let Some(e) = b
        .extra_stats
        .get_mut(KEY)
        .and_then(|v| v["entries"].as_array_mut())
        .and_then(|a| a.iter_mut().find(|v| v["recipeId"] == recipe))
    else {
        return;
    };
    fn add(v: &mut Value, key: &str, n: i64) {
        v[key] = Value::from(v[key].as_i64().unwrap_or(0).saturating_add(n));
    }
    add(e, "fills", n);
    add(e, "earned", fee);
    let report = b
        .extra_stats
        .entry("production")
        .or_insert_with(|| json!({}));
    if !report.is_object() {
        *report = json!({});
    }
    add(report, "crafts", n);
    add(report, "customers", 1);
    add(report, "revenue", fee);
    report["lastRecipeId"] = Value::from(recipe);
    report["at"] = Value::from(now);
}
