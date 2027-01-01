//! Compact per-owner bills for personal crafting. A reservation changes
//! what may be sold, not inventory or a workshop's access to its own goods.
use super::*;
use l2_bot_economy_core::item_disposition::{
    self as rules, CraftProviderInput, EquipmentPlanInput as Plan, InventoryItemInput as Item,
    ItemDispositionCatalog as Catalog, PlanMaterialInput, RecipeEntry, RecipeMaterial, RecipeType,
    RetainedChainEntry,
};

pub(super) fn catalog(world: &LoadedWorldData) -> Catalog {
    let mut all: Vec<_> = world
        .recipes_by_id
        .values()
        .filter(|r| {
            r.recipe_type == "dwarven" && r.recipe_id > 0 && r.product_id > 0 && r.product_count > 0
        })
        .collect();
    // Prefer the deterministic component recipe, then the C4 recipe id.
    all.sort_unstable_by_key(|r| (std::cmp::Reverse(r.success_rate), r.recipe_id));
    Catalog::new(
        [],
        all.into_iter().map(|r| RecipeEntry {
            recipe_id: r.recipe_id as u32,
            recipe_item_id: r.recipe_item_id as u32,
            product_id: r.product_id as u32,
            product_count: f64::from(r.product_count),
            recipe_type: RecipeType::Dwarven,
            materials: r
                .materials
                .iter()
                .filter(|m| m.self_id > 0 && m.amount > 0)
                .map(|m| RecipeMaterial {
                    self_id: m.self_id as u32,
                    amount: f64::from(m.amount),
                })
                .collect(),
        }),
        [],
        [],
    )
}

fn number(v: &Value) -> Option<u32> {
    u32::try_from(v.as_u64()?).ok().filter(|&n| n > 0)
}

fn read(catalog: &Catalog, p: &Value) -> Option<Plan> {
    if !matches!(p["clanGoal"], Value::Null | Value::Bool(false))
        || p["levelingRecovery"] == true
        || p["reason"] == "cancelled"
    {
        return None;
    }
    let status = p["status"].as_str()?;
    if !matches!(
        status,
        "active" | "blocked" | "deferred" | "component_ready" | "ready_to_craft"
    ) {
        return None;
    }
    let recipe = number(&p["recipeId"])?;
    let r = catalog.recipe_by_recipe_id(recipe)?;
    let target = number(&p["target"]["selfId"])?;
    if r.product_id != target {
        return None;
    }
    let amount = p["outputAmount"].as_u64().unwrap_or(1);
    if !(1..=64).contains(&amount) {
        return None;
    }
    let batches = (amount as f64 / r.product_count).ceil();
    let components = p["componentRecipes"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, val)| {
            let item = key.parse().ok()?;
            let sub = number(val)?;
            (catalog.recipe_by_recipe_id(sub)?.product_id == item).then_some((item, sub))
        })
        .collect();
    let providers: HashMap<u32, CraftProviderInput> = p["craftProviders"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, val)| {
            Some((
                key.parse().ok()?,
                CraftProviderInput {
                    public_station: val["publicStation"] == true,
                    known: val["known"] == true,
                    workshop: val["workshop"] == true,
                },
            ))
        })
        .collect();
    // A blocked personal key-part hunt already owns its drops. Read
    // amounts from the recipe table, never from a stale "next" step.
    Some(Plan {
        status: "active".into(),
        strategy: "craft".into(),
        target_self_id: target,
        recipe_id: recipe,
        materials: r
            .materials
            .iter()
            .filter(|m| {
                m.self_id != r.recipe_item_id
                    || providers.get(&recipe).is_some_and(|v| !v.public_station)
            })
            .map(|m| PlanMaterialInput {
                self_id: m.self_id,
                amount: m.amount * batches,
                owned: None,
            })
            .collect(),
        craft_providers: providers,
        component_recipes: components,
        ..Default::default()
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Share {
    primary: i64,
    retained: i64,
}

#[derive(Clone, Debug)]
pub(in crate::game_server::bots) struct Bill {
    target: u32,
    rows: Box<[(u32, Share)]>,
}

fn input_amounts(catalog: &Catalog, p: &Value, inv: &HashMap<u32, Item>) -> Option<Bill> {
    let primary = read(catalog, p);
    let mut previous = p;
    let mut retained = Vec::<RetainedChainEntry>::new();
    while let Some(older) = previous.get("inputPreparation").filter(|v| v.is_object()) {
        if let Some(plan) = read(catalog, older) {
            retained.push((plan, true, None));
        }
        previous = older;
    }
    let mut all = BTreeMap::<u32, Share>::new();
    if let Some(plan) = primary.as_ref() {
        let amounts = rules::equipment_material_amounts(catalog, inv, plan, true, true, None);
        let held = if p["status"] == "deferred" && p["reason"] == "wish_focus" {
            p["heldInputs"].as_object()
        } else {
            None
        };
        for (id, n) in amounts {
            let limit = held.map_or(i64::MAX, |v| {
                v.get(&id.to_string()).and_then(Value::as_i64).unwrap_or(0)
            });
            let qty = (n as i64).min(limit).min(i32::MAX as i64);
            if qty > 0 {
                all.entry(id).or_default().primary = qty;
            }
        }
    }
    for (id, n) in
        rules::retained_equipment_amounts(catalog, p["reason"] == "cancelled", &retained, inv)
    {
        if n >= 1. {
            all.entry(id).or_default().retained = (n as i64).min(i32::MAX as i64);
        }
    }
    if all.is_empty() {
        return None;
    }
    Some(Bill {
        target: primary.map_or(0, |r| r.target_self_id),
        rows: all.into_iter().collect(),
    })
}

impl Bill {
    pub(in crate::game_server::bots::living_world::economy) fn contains(&self, id: u32) -> bool {
        self.share(id).is_some()
    }

    fn build(catalog: &Catalog, b: &BotState) -> Option<Box<Self>> {
        let plan = b.extra_stats.get("equipmentPlan")?;
        if plan["reason"] == "cancelled"
            || !plan["recipeId"].is_number() && !plan["inputPreparation"].is_object()
        {
            return None;
        }
        let mut inv = HashMap::<u32, Item>::new();
        for it in &b.profile.as_ref()?.kit.items {
            if it.equipped {
                continue;
            }
            let v = inv.entry(it.self_id).or_insert_with(|| Item {
                self_id: it.self_id,
                ..Default::default()
            });
            v.amount += it.amount as f64;
        }
        for d in &b.bag.edits {
            let v = inv.entry(d.self_id).or_insert_with(|| Item {
                self_id: d.self_id,
                ..Default::default()
            });
            v.amount += d.amount as f64;
        }
        input_amounts(catalog, plan, &inv).map(Box::new)
    }
    pub(super) fn share(&self, id: u32) -> Option<Share> {
        let idx = self.rows.binary_search_by_key(&id, |row| row.0).ok()?;
        Some(self.rows[idx].1)
    }
}

// Both stores are live. In particular, a fresh cold drop or a pending
// warehouse debit may move the split without changing the recipe.
impl BotState {
    fn reserved_share(&self, id: u32, for_product: u32) -> Option<Share> {
        let bill = self.project_stock.as_deref()?;
        let mut part = bill.share(id)?;
        if for_product != 0 && bill.target == for_product {
            part.primary = 0;
        }
        Some(part)
    }

    pub(in crate::game_server::bots::living_world::economy) fn reserved_bag(&self, id: u32) -> i64 {
        let Some(s) = self.reserved_share(id, 0) else {
            return 0;
        };
        // Live orders take what is in the bag first. Ignore split legacy
        // stacks that the warehouse transfer API cannot withdraw.
        let paused = self.project_paused();
        if !paused && s.retained == 0 {
            return s.primary;
        }
        let listed = self
            .extra_stats
            .get(KEY)
            .and_then(|p| p.get(id.to_string()))
            .and_then(Value::as_i64)
            .unwrap_or_default()
            .max(0);
        let bank = Market::available(self, id).saturating_sub(listed).max(0);
        let (current, previous) = rules::stored_equipment_row(
            bank as f64,
            self.spare(id) as f64,
            s.primary as f64,
            s.retained as f64,
            paused,
        );
        s.primary + s.retained - current as i64 - previous as i64
    }

    fn project_paused(&self) -> bool {
        self.extra_stats
            .get("equipmentPlan")
            .is_some_and(|p| p["status"] == "deferred")
    }

    pub(in crate::game_server::bots::living_world::economy) fn project_free(
        &self,
        id: u32,
        product: u32,
        bag: i64,
        bank: i64,
    ) -> (i64, i64) {
        let Some(s) = self.reserved_share(id, product) else {
            return (bag, bank);
        };
        let (current, previous) = rules::stored_equipment_row(
            bank.max(0) as f64,
            bag.max(0) as f64,
            s.primary as f64,
            s.retained as f64,
            self.project_paused(),
        );
        let stored = current as i64 + previous as i64;
        (
            (bag - (s.primary + s.retained - stored)).max(0),
            (bank - stored).max(0),
        )
    }
}

impl Market {
    pub(in crate::game_server::bots::living_world::economy) fn refresh(
        &mut self,
        b: &mut BotState,
    ) {
        b.project_stock = self.catalog.as_ref().and_then(|c| Bill::build(c, b));
        let Some(bill) = &b.project_stock else {
            return;
        };
        // Touch only goods this character already advertised.
        if !b.extra_stats.contains_key(KEY) {
            return;
        }
        let listed: Vec<_> = bill
            .rows
            .iter()
            .filter_map(|&(id, _)| self.rows.get(&id)?.owners.get(&b.id).map(|&n| (id, n)))
            .collect();
        for (id, n) in listed {
            self.protect(b, id, n);
        }
    }

    pub(super) fn protect(&mut self, b: &mut BotState, id: u32, listed: i64) {
        if b.project_stock
            .as_ref()
            .is_none_or(|stock| stock.share(id).is_none())
        {
            self.post(b, id, listed);
            return;
        }
        let held = self.holds.held(id, b.id).min(listed);
        let bank = (Self::available(b, id) - held).max(0);
        let (_, free) = b.project_free(id, 0, b.spare(id), bank);
        self.post(b, id, listed.min(held + free));
        if held > 0 {
            self.pending.insert((b.id, id));
        }
    }

    /// A restored commission's claims arrive with its buyer, potentially
    /// after its seller. Reconcile them once the whole trip census is known.
    pub(in crate::game_server::bots::living_world::economy) fn reconcile(
        &mut self,
        bots: &mut [BotState],
        by_id: &HashMap<i64, usize>,
    ) {
        if self.pending.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.pending);
        for (owner, id) in pending.drain() {
            let Some(b) = by_id.get(&owner).and_then(|&i| bots.get_mut(i)) else {
                continue;
            };
            let listed = b
                .extra_stats
                .get(KEY)
                .and_then(|p| p.get(id.to_string()))
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .min(Self::available(b, id));
            if listed <= 0 {
                self.post(b, id, 0);
                continue;
            }
            self.protect(b, id, listed);
        }
        if self.pending.is_empty() {
            self.pending = pending;
        }
    }
}

#[cfg(test)]
mod reference {
    use super::*;

    #[test]
    fn recursive_c4_ingredient_quantities_match_original_item_disposition() {
        let data = crate::game_server::teleport::tests::setup_runtime();
        let catalog = catalog(&data.1.world_data);
        let cases: Vec<Value> = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/bot-recipe-stock.json"
        )))
        .unwrap();
        assert_eq!(cases.len(), 12);
        for case in cases {
            let p = json!({"status":"active","strategy":"craft","recipeId":case["recipeId"],"target":{"selfId":case["product"]}});
            let inv = case["owned"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(id, n)| {
                    let self_id = id.parse().unwrap();
                    (
                        self_id,
                        Item {
                            self_id,
                            amount: n.as_f64().unwrap(),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            let bill = input_amounts(&catalog, &p, &inv).unwrap();
            let actual = bill
                .rows
                .iter()
                .map(|(id, share)| (*id, share.primary))
                .collect::<BTreeMap<_, _>>();
            assert_eq!(
                json!(actual),
                case["expected"],
                "recipe {}, inventory {}",
                case["recipeId"],
                case["owned"]
            );
        }
    }
}
