//! Native ClanOrderCrafting. A review plans a single batch and selects an
//! actual provider per recipe, including intermediate products.
use super::*;
use crate::persistence::bot_clans::tasks::order_recipe as eligible;
use l2_items_core::recipe_items::RecipeEntry;
use requirements::Demand;
mod execute;
mod requirements;
pub(in crate::game_server::bots::living_world) use execute::draw;

pub(super) fn recipes(w: &LoadedWorldData, id: u32) -> impl Iterator<Item = &RecipeEntry> {
    w.recipes_by_item_id
        .values()
        .filter(move |r| eligible(r) && r.product_id == id as i32)
}
#[derive(Default)]
pub(super) struct Patterns(HashMap<u32, Vec<i32>>);
impl Patterns {
    pub(super) fn build(w: &LoadedWorldData) -> Self {
        let mut map = Self::default();
        for r in w.recipes_by_item_id.values().filter(|r| eligible(r)) {
            map.0
                .entry(r.product_id as u32)
                .or_default()
                .push(r.recipe_id);
        }
        for entries in map.0.values_mut() {
            entries.retain(|id| w.recipes_by_id.contains_key(id));
            entries.sort_unstable_by_key(|id| {
                (std::cmp::Reverse(w.recipes_by_id[id].success_rate), *id)
            });
        }
        map
    }
}
#[derive(Debug, Clone, Copy)]
struct Provider {
    recipe: i32,
    index: usize,
    known: bool,
}
struct Book<'a> {
    living: &'a LivingWorld,
    world: &'a LoadedWorldData,
    members: Vec<usize>,
}
impl Book<'_> {
    fn recipe(&self, p: Provider) -> &RecipeEntry {
        &self.world.recipes_by_id[&p.recipe]
    }
    fn provider(&self, id: u32) -> Option<Provider> {
        let l = self.living;
        let options = l.finance.tasks.patterns.0.get(&id)?;
        options.iter().find_map(|&recipe| {
            let r = self.world.recipes_by_id.get(&recipe)?;
            self.members
                .iter()
                .filter_map(|&index| {
                    let b = &l.bots[index];
                    let rank = economy::order_craft_level(b);
                    if rank < r.level {
                        return None;
                    }
                    Some(Provider {
                        recipe,
                        index,
                        known: l.suppliers.order_recipe_known(b, recipe),
                    })
                })
                .min_by_key(|p| (!p.known, l.bots[p.index].id))
        })
    }
}
fn name(w: &LoadedWorldData, id: u32) -> String {
    w.item_wire
        .get(&id)
        .map(|m| m.name.clone())
        .unwrap_or_else(|| format!("Item {id}"))
}
fn inventory(b: &BotState, warehouse: &HashMap<u32, i64>) -> HashMap<u32, i64> {
    let mut stock = warehouse.clone();
    if let Some(p) = &b.profile {
        for it in &p.kit.items {
            if !it.equipped
                && it.enchant == 0
                && it.amount > 0
                && !economy::order_protected(b, it.self_id)
                && !b.commissions.iter().any(|&(_, obj)| obj == Some(it.id))
            {
                let qty = stock.entry(it.self_id).or_default();
                *qty = qty.saturating_add(it.amount);
            }
        }
    }
    for edit in &b.bag.edits {
        if edit.enchant != 0 || economy::order_protected(b, edit.self_id) {
            continue;
        }
        let n = stock.entry(edit.self_id).or_default();
        *n = n.saturating_add(edit.amount).max(0);
    }
    stock
}

impl LivingWorld {
    pub(super) fn craft_plan(
        &self,
        w: &LoadedWorldData,
        db: &WorldStore,
        clan: i64,
        q: &Settings,
        remaining: i64,
        roster: &[i64],
        now: i64,
    ) -> io::Result<Value> {
        let mut plan = json!({"kind":"prepare","selectedAt":now});
        let book = Book {
            living: self,
            world: w,
            members: roster
                .iter()
                .filter(|id| q.assigned(**id))
                .filter_map(|id| self.by_id.get(id).copied())
                .filter(|&i| {
                    let b = &self.bots[i];
                    b.clan_id == clan
                        && b.phase == "cold"
                        && !b.dead
                        && b.hp > 0.
                        && !matches!(b.activity.as_str(), "dead" | "respawning")
                })
                .collect(),
        };
        let provider = book.provider(q.item_id);
        let Some(r) = provider.map(|p| book.recipe(p)).or_else(|| {
            self.finance
                .tasks
                .patterns
                .0
                .get(&q.item_id)
                .and_then(|rs| rs.first())
                .and_then(|id| w.recipes_by_id.get(id))
        }) else {
            plan["reasonCode"] = "clan_craft_recipe_unavailable".into();
            return Ok(plan);
        };
        let mut craft = json!({"recipeId":r.recipe_id,"recipeItemId":r.recipe_item_id,"level":r.level,"successRate":r.success_rate,
            "productCount":r.product_count,"remaining":remaining,"stage":"blocked","materials":[],
            "crafterId":null,"crafterName":null,"learned":false});
        let Some(p) = provider else {
            plan["craft"] = craft;
            plan["reasonCode"] = "clan_craft_crafter_unavailable".into();
            return Ok(plan);
        };
        let crafter = &self.bots[p.index];
        craft["crafterId"] = crafter.id.into();
        craft["crafterName"] = crafter.name.clone().into();
        craft["learned"] = p.known.into();
        let warehouse = db.order_materials(clan)?;
        let mut customer = crafter;
        let mut stock = inventory(customer, &warehouse);
        let mut demand = Demand::for_provider(&book, p, &stock);
        if demand.shortages(&stock)
            && let Some(&i) = book
                .members
                .iter()
                .find(|&&i| i != p.index && adventurer(&self.bots[i]))
        {
            customer = &self.bots[i];
            stock = inventory(customer, &warehouse);
            demand = Demand::for_provider(&book, p, &stock);
        }
        craft["customerId"] = customer.id.into();
        craft["customerName"] = customer.name.clone().into();
        let mut farm = None;
        let mut materials = Vec::new();
        let assigned = book
            .members
            .iter()
            .map(|&i| self.bots[i].id)
            .collect::<Vec<_>>();
        for (&id, &required) in &demand.inputs {
            let available = stock.get(&id).copied().unwrap_or(0);
            let missing = (required - available).max(0);
            let component = demand.components.contains(&id);
            materials.push(
                json!({"selfId":id,"name":name(w,id),"required":required,"available":available,
                "missing":missing,"component":component}),
            );
            if missing > 0 && !component && farm.is_none() && demand.next.is_none() {
                farm = self
                    .source_for_order(w, id, &assigned, false)
                    .map(|spot| (id, spot));
            }
        }
        craft["materials"] = materials.into();
        if let Some(next) = demand.next {
            let step = book.recipe(next);
            let root = step.recipe_id == r.recipe_id;
            plan["kind"] = "craft".into();
            plan["reasonCode"] = if root {
                "clan_craft_ready"
            } else {
                "clan_craft_component_ready"
            }
            .into();
            craft["stage"] = if root { "crafting" } else { "components" }.into();
            craft["nextItemName"] = name(w, step.product_id as u32).into();
            craft["nextRecipeId"] = step.recipe_id.into();
            craft["providerId"] = self.bots[next.index].id.into();
        } else if let Some((id, spot)) = farm {
            plan["kind"] = "farm".into();
            farm::target(&mut plan, spot);
            plan["reasonCode"] = "clan_craft_collecting_materials".into();
            craft["stage"] = "resources".into();
            craft["nextItemId"] = id.into();
            craft["nextItemName"] = name(w, id).into();
        } else {
            plan["reasonCode"] = "clan_craft_material_source_unavailable".into();
        }
        plan["craft"] = craft;
        Ok(plan)
    }
}
