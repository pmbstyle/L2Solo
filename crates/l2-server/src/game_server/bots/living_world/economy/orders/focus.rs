//! Persist a personal recipe choice only when a usable upgrade is blocked.
//! This is an intention. Physical ingredients, prices and the maker are
//! reviewed again when the existing workshop order actually starts.
use super::*;
use l2_bot_party_core::pop_planning_ext::{CraftRemainingInput, craft_party_remaining};

const KEY: &str = "equipmentPlan";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::game_server::bots::living_world) struct Project {
    pub target: u32,
    pub recipe: i32,
    pub item: u32,
    pub total: i64,
    slot: i32,
}

fn id(row: &Value) -> Option<u32> {
    u32::try_from(row.as_u64()?).ok().filter(|&id| id > 0)
}
fn owns(b: &BotState, item: u32) -> bool {
    b.spare(item) > 0
        || b.profile
            .as_ref()
            .is_some_and(|p| p.kit.items.iter().any(|r| r.self_id == item && r.equipped))
}

impl Project {
    fn from_recipe(w: &LoadedWorldData, recipe: i32, count: i64) -> Option<Self> {
        let r = w.recipe_by_id(recipe)?;
        if r.product_count != 1 || count < 1 || r.recipe_type != "dwarven" {
            return None;
        }
        let target = u32::try_from(r.product_id).ok()?;
        let slot = w.item_wire.get(&target)?.slot as i32;
        if slot < 1
            || !gear::validated(w, target)
            || !matches!(
                shots::normalize_rank(&w.static_world.get_item_meta(target)?.rank),
                "b" | "a"
            )
        {
            return None;
        }
        // C4 lists the key part immediately after the scroll. An ordered
        // recipe is important here. The sorted shopping bill loses that order.
        let part = r.materials.iter().find(|v| v.self_id != r.recipe_item_id)?;
        let item = u32::try_from(part.self_id).ok()?;
        let total = i64::from(part.amount).checked_mul(count)?;
        if total < 1
            || total > i64::from(i32::MAX)
            || w.static_world.get_item_meta(item)?.kind != "Other.Material"
        {
            return None;
        }
        Some(Self {
            target,
            slot,
            recipe,
            item,
            total,
        })
    }

    pub(in crate::game_server::bots::living_world) fn read(
        w: &LoadedWorldData,
        b: &BotState,
    ) -> Option<Self> {
        let p = b.extra_stats.get(KEY)?;
        if !matches!(p["status"].as_str()?, "blocked" | "deferred" | "active")
            || !matches!(p["clanGoal"], Value::Null | Value::Bool(false))
            || p["levelingRecovery"] == true
        {
            return None;
        }
        let recipe = i32::try_from(id(&p["recipeId"])?).ok()?;
        let plan = Self::from_recipe(w, recipe, p["outputAmount"].as_i64().unwrap_or(1))?;
        (id(&p["target"]["selfId"])? == plan.target
            && p["target"]["slot"]
                .as_i64()
                .is_none_or(|slot| slot == i64::from(plan.slot)))
        .then_some(plan)
    }

    pub(in crate::game_server::bots::living_world) fn remaining(
        self,
        b: &BotState,
        stored: i64,
        quota: Option<(i64, i64)>,
    ) -> i64 {
        let Some(plan) = b.extra_stats.get(KEY) else {
            return 0;
        };
        let (limit, collected) = quota.unwrap_or_default();
        craft_party_remaining(&CraftRemainingInput {
            has_goal: true,
            plan_target_id: f64::from(id(&plan["target"]["selfId"]).unwrap_or(0)),
            goal_target_id: self.target.into(),
            plan_status: plan["status"].as_str().map(str::to_owned),
            goal_target_owned: f64::from(owns(b, self.target) as u8),
            unseal_source_owned: f64::from(
                id(&plan["unseal"]["sourceId"]).is_some_and(|s| owns(b, s)) as u8,
            ),
            required_total: self.total as f64,
            item_owned: b.spare(self.item) as f64,
            stored: stored as f64,
            has_quota: quota.is_some(),
            quota: limit as f64,
            collected: collected as f64,
        }) as i64
    }
}

impl Directory {
    fn missing_part(
        &self,
        w: &LoadedWorldData,
        shops: &Suppliers,
        b: &BotState,
    ) -> Option<Project> {
        if self.ready.is_empty() || b.level < 52 {
            return None;
        }
        let fit = gear::Fitting::new(w, b)?;
        let cap = fit.acquisition_cap();
        if cap < 3 {
            return None;
        }
        let mut best = None;
        let mut score = (0, 0., 0, i64::MIN);
        let held = Project::read(w, b);
        for goal in &self.ready {
            if goal.priority < score.0 {
                break;
            }
            if !(3..=4).contains(&goal.grade) || goal.grade > cap {
                continue;
            }
            let Some(project) = Project::from_recipe(w, goal.id.abs(), 1) else {
                continue;
            };
            if materials::pledged(&b.extra_stats, project.item) || b.spare(project.target) > 0 {
                continue;
            }
            let Some(maker) = self.maker(b.id, goal.id) else {
                continue;
            };
            let Some(gain) = fit.gain(project.target) else {
                continue;
            };
            // A live plan is stable across new quotes while it still improves
            // the kit. Do not abandon collected parts when the final one lands.
            if held == Some(project) {
                return held;
            }
            let have = b
                .spare(project.item)
                .saturating_add(shops.materials.held(b, project.item));
            if have >= project.total
                || self.npc(project.item).is_some()
                || shops
                    .materials
                    .quote(b.id, project.item)
                    .is_some_and(|(n, _)| n >= project.total - have)
            {
                continue;
            }
            let chance = w.recipe_by_id(project.recipe)?.success_rate;
            let rank = (goal.priority, gain, chance, -maker.price);
            if rank > score {
                score = rank;
                best = Some(project);
            }
        }
        best
    }
}

impl Suppliers {
    pub(in crate::game_server::bots::living_world) fn material_progress(
        &self,
        w: &LoadedWorldData,
        b: &BotState,
        p: Project,
    ) -> Option<(i64, Option<(i64, i64)>)> {
        // The planner can read its own private storage, never stock that
        // is already held for somebody else or assigned to the clan.
        if b.level < 52
            || materials::pledged(&b.extra_stats, p.item)
            || gear::Fitting::new(w, b)?.comparison(p.target).is_none()
        {
            return None;
        }
        Some((
            self.materials.held(b, p.item),
            self.materials.quote(b.id, p.item),
        ))
    }

    pub(in crate::game_server::bots::living_world::economy) fn defer_project(
        &mut self,
        w: &LoadedWorldData,
        b: &mut BotState,
        now: i64,
    ) -> bool {
        if b.level < 52 || !crate::game_server::bots::chatter::adventurer(b) {
            return false;
        }
        let prior = b.extra_stats.get(KEY);
        if let Some(p) = prior
            && p["nativeRecipe"] != true
            && p["status"] != "complete"
        {
            return false;
        }
        let Some(p) = self.orders.missing_part(w, self, b) else {
            if let Some(p) = prior
                && p["nativeRecipe"] == true
                && p["status"] != "complete"
            {
                let done = id(&p["target"]["selfId"]).is_some_and(|i| owns(b, i));
                if done {
                    b.extra_stats.get_mut(KEY).expect("focus was initialized")["status"] =
                        json!("complete");
                } else if self.orders.ready.is_empty() {
                    b.extra_stats.get_mut(KEY).expect("focus was initialized")["status"] =
                        json!("deferred");
                } else {
                    b.extra_stats.remove(KEY);
                }
                self.materials.refresh(b);
            }
            return false;
        };
        if let Some(old) = prior
            && old["nativeRecipe"] == true
            && Project::read(w, b) == Some(p)
        {
            b.extra_stats.get_mut(KEY).expect("focus was initialized")["status"] = json!("blocked");
            self.materials.refresh(b);
            return false;
        }
        b.extra_stats.insert(
            KEY.into(),
            json!({
                "nativeRecipe":true,"strategy":"craft","status":"blocked","at":now,
                "recipeId":p.recipe,"outputAmount":1,"target":{"selfId":p.target,"slot":p.slot},
                "next":{"itemId":p.item,"amount":p.total}
            }),
        );
        self.materials.refresh(b);
        true
    }
}

impl BotState {
    pub(in crate::game_server::bots::living_world::economy) fn project_status(
        &mut self,
        product: u32,
        status: &'static str,
    ) {
        if let Some(p) = self.extra_stats.get_mut(KEY)
            && id(&p["target"]["selfId"]) == Some(product)
            && !matches!(&p["clanGoal"], Value::Object(_) | Value::Bool(true))
        {
            p["status"] = json!(status);
            if status == "complete" {
                self.project_stock = None;
            }
        }
    }
}

#[cfg(test)]
impl BotState {
    pub(in crate::game_server::bots::living_world) fn complete_c_kit(&mut self) {
        use l2_items_core::paperdoll::*;
        let kit = &mut self.profile.as_mut().unwrap().kit;
        let mut base = kit.items.iter().find(|r| r.equipped).unwrap().clone();
        base.amount = 1;
        base.enchant = 0;
        kit.items.retain(|r| !r.equipped);
        for (slot, id) in [
            (SLOT_EAR_L, 855),
            (SLOT_EAR_R, 855),
            (SLOT_NECK, 917),
            (SLOT_FINGER_L, 885),
            (SLOT_FINGER_R, 885),
            (SLOT_HEAD, 2414),
            (SLOT_WEAPON, 286),
            (SLOT_HANDS, 2462),
            (SLOT_FEET, 2438),
            (SLOT_FULL_ARMOR, 356),
        ] {
            base.id = i64::from(slot) + 30000;
            base.slot = slot;
            base.self_id = id;
            kit.items.push(base.clone());
        }
    }
}

impl Suppliers {
    pub(in crate::game_server::bots::living_world) fn ready_for_project(
        &self,
        w: &LoadedWorldData,
        b: &BotState,
    ) -> bool {
        if b.profile
            .as_ref()
            .is_some_and(|p| p.ammo.arrow != 0 && b.spare(p.ammo.arrow) == 0)
            || wishes::preferred_item(b).is_some()
        {
            return false;
        }
        self.would_stay(w, b)
    }
}
