use super::*;
use crate::persistence::bot_clans::tasks::craft::{Batch, materials};
use l2_cold_world_core::rng::ColdRng;

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn make_order_batch(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        owner: Owner,
        order: &Order,
        now: i64,
        roll: f64,
    ) -> io::Result<bool> {
        let plan = &order.plan["craft"];
        let index = |field: &str| {
            plan[field]
                .as_i64()
                .and_then(|id| self.by_id.get(&id))
                .copied()
        };
        let Some(smith) = index("providerId") else {
            return Ok(false);
        };
        let Some(customer) = index("customerId") else {
            return Ok(false);
        };
        let Some(recipe) = plan["nextRecipeId"]
            .as_i64()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(|id| w.recipe_by_id(id))
        else {
            return Ok(false);
        };
        let crafter = &self.bots[smith];
        let buyer = &self.bots[customer];
        let mp = f64::from(recipe.mp_cost.max(0));
        if crafter.mp < mp
            || !crafter.mp.is_finite()
            || owner.level < 1
            || [crafter, buyer].iter().any(|b| {
                b.clan_id != owner.clan
                    || b.phase != "cold"
                    || b.dead
                    || b.hp <= 0.
                    || b.errand.is_some()
                    || b.clan_duty()
                    || b.observing_raid.is_some()
                    || b.courier.is_some()
                    || self.is_trading(b.id)
                    || !self.owns_balances(b)
                    || self.bot_visibility.is_pve_active(b.id)
                    || self.bot_visibility.is_retaliating(b.id)
            })
        {
            return Ok(false);
        }
        if self.bots[customer].wait_for_order(now) || self.bots[smith].wait_for_order(now) {
            return Ok(false);
        }
        let crafter = &self.bots[smith];
        let buyer = &self.bots[customer];
        if customer != smith && !economy::member_in_reach(buyer, crafter) {
            self.visit_order_smith(customer, smith, order, recipe.recipe_id, now);
            return Ok(false);
        }
        let known = self.suppliers.order_recipe_known(crafter, recipe.recipe_id);
        let stock = inventory(buyer, &HashMap::new());
        let mut personal = materials(recipe, !known, 1);
        personal.retain(|id, n| {
            *n = (*n).min(stock.get(id).copied().unwrap_or(0));
            *n > 0
        });
        let mut rows = vec![bot_life_row(crafter, now)];
        rows[0].mp -= mp;
        let mut bags = vec![crafter.bag.changes(crafter.id)];
        if smith != customer {
            rows.push(bot_life_row(buyer, now));
            bags.push(buyer.bag.changes(buyer.id));
        }
        let result = db.craft_order(
            &rows,
            &bags,
            Batch {
                owner,
                order,
                recipe: recipe.recipe_id,
                customer: buyer.id,
                smith: crafter.id,
                known,
                personal,
                roll,
                now,
            },
        )?;
        if !known {
            self.suppliers
                .remember_order_recipe(crafter.id, recipe.recipe_id);
        }
        self.accept_clan_batch(&rows, result.items);
        self.bots[smith].mp = rows[0].mp;
        self.reload_committed_kits(w, db);
        self.work.clan_order_crafts += 1;
        if result.made > 0 {
            self.work.clan_order_produced += result.made as u64;
        } else {
            self.work.clan_order_failures += 1;
        }
        Ok(true)
    }
}

pub(in crate::game_server::bots::living_world) fn draw(order: &Order, now: i64) -> f64 {
    FastRng::from_seed(hash64(
        order.id as u64 ^ (order.revision as u64).rotate_left(15) ^ (now as u64).rotate_left(29),
    ))
    .next_f64()
}
