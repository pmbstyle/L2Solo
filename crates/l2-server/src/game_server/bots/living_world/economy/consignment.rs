//! Only the stock index is a snapshot. An order is paid on arrival, after
//! checking the workshop, price, both wallets and both physical inventories.
//! The same checkpoint contains the two bag deltas, wallets and gnomeStock.
use super::*;
use l2_bot_economy_core::merchant_stock::{
    self as stock, AllowanceEntry, BuyerContext, CrafterOffer, GnomeStockEntry, Grade,
    MerchantCatalogEngine, RestockActorInput, SupplierRole,
};
use std::collections::BTreeMap;

type Ledger = BTreeMap<u32, GnomeStockEntry>;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Order {
    pub owner: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counter: Option<market::Counter>,
    pub id: u32,
    pub price: i64,
    #[serde(default)]
    pub target: Option<i64>,
    #[serde(default)]
    pub units: Option<i64>,
}

#[derive(Default)]
pub(super) struct Workshops {
    pub(super) catalog: MerchantCatalogEngine,
    assortments: HashMap<(String, SupplierRole, u32), Arc<[CrafterOffer]>>,
    pub(super) gear: Vec<(i64, u32)>,
    pub(super) targets: HashMap<u32, f64>,
    pub(super) by_item: HashMap<u32, Vec<Offer>>,
}

impl Workshops {
    pub(super) fn build(catalog: MerchantCatalogEngine) -> Self {
        Self {
            catalog,
            ..Default::default()
        }
    }

    fn assortment(&mut self, b: &BotState, role: SupplierRole) -> Arc<[CrafterOffer]> {
        let class = role_class(b);
        std::sync::Arc::clone(self.assortments
            .entry((b.town.clone(), role, class))
            .or_insert_with(|| {
                let mut offers = self.catalog.crafter_town_offers(
                    role,
                    &b.town,
                    BuyerContext {
                        raw_class_id: Some(b.class_id),
                        role_class_id: Some(class),
                        is_station_trader: role == SupplierRole::Trader,
                    },
                );
                // A second reserve at the same counter is not another stack.
                offers.sort_by_key(|q| (q.self_id, q.price as i64));
                offers.dedup_by_key(|q| q.self_id);
                offers.into()
            }))
    }

    pub(super) fn offers(&self, id: u32) -> &[Offer] {
        self.by_item.get(&id).map_or(&[], Vec::as_slice)
    }

    // A traveller owns no goods until arrival. Count projected demand while
    // routing later buyers so an entire field does not race to one counter.
    pub(super) fn claim(&mut self, order: Order) {
        let Some(offers) = self.by_item.get_mut(&order.id) else {
            return;
        };
        if let Some(q) = offers
            .iter_mut()
            .find(|q| q.supplier == Some(order.owner) && q.counter == order.counter)
        {
            q.available = (q.available - order.units.unwrap_or_default().max(0)).max(0);
        }
    }

    pub(super) fn quote(&self, buyer: &BotState, id: u32) -> Option<Offer> {
        self.find(buyer, id, 1)
    }

    pub(super) fn find(&self, buyer: &BotState, id: u32, minimum: i64) -> Option<Offer> {
        self.by_item
            .get(&id)?
            .iter()
            .copied()
            .filter(|q| q.supplier != Some(buyer.id) && q.available >= minimum)
            .min_by_key(|q| {
                (
                    q.price,
                    (distance(buyer, q.at) as i64) / 4000,
                    // Spread equal quotes in the same town, preferring a full lot.
                    std::cmp::Reverse((q.available / 1000).min(3)),
                    hash64(buyer.id as u64 ^ q.supplier.unwrap_or_default() as u64),
                )
            })
    }

    fn supply(
        &mut self,
        world: &LoadedWorldData,
        bot: &mut BotState,
        work: &mut BotWork,
        now: i64,
        shown: &mut HashSet<String>,
        role: SupplierRole,
        production: &production::Workshop,
    ) {
        let assortment = self.assortment(bot, role);
        if assortment.is_empty() {
            return;
        }
        if role == SupplierRole::Crafter {
            storage::supplier_visit(world, bot, &self.targets, work);
        }
        let Some((_, load, _, max_load)) = bot.inventory_limits(world) else {
            return;
        };
        let mut actor = RestockActorInput {
            role: Some(role),
            level: bot.level.into(),
            craft_level: craft_level(bot).into(),
            carry_room: ((max_load * 0.5).ceil() - 1. - load).max(0.),
            gnome_stock: ledger(bot),
            gnome_allowance: allowance(bot),
        };
        let mut held = held(bot);
        // Recover due units from imported saves or sales outside the last
        // visit before deciding the size of this visit's new consignment.
        pay_due(bot, &mut actor.gnome_stock, &held, work);
        // Pay out any old consignment before manufacturing with owned
        // materials. Production increases stock without increasing debt.
        if role == SupplierRole::Crafter
            && let Some(id) = production.make(world, bot, work, &self.targets, &assortment)
        {
            held = self::held(bot);
            if let Some((_, after, _, capacity)) = bot.inventory_limits(world) {
                actor.carry_room = ((capacity * 0.5).ceil() - 1. - after).max(0.);
            }
            if !actor.gnome_stock.contains_key(&id)
                && let Some(offer) = assortment.iter().find(|q| q.self_id == id)
            {
                let debt = stock::consign_patch(None, offer, 0.);
                actor.gnome_stock.insert(id, debt);
                save_entry(bot, id, debt);
            }
        }
        let empty = HashMap::new();
        let parked = parked(bot);
        let plan = self.catalog.restock_with_shot_targets(
            &actor,
            &assortment,
            &empty,
            &held,
            &parked,
            &empty,
            shown,
            now as f64,
            &self.targets,
        );
        let mut pools = plan.allowance.unwrap_or_default();
        for row in plan.rows {
            let id = row.self_id;
            let Some(offer) = assortment.iter().find(|q| q.self_id == id) else {
                continue;
            };
            let count = row.amount as i64;
            let gear = row.grade.is_some();
            if !world
                .item_wire
                .get(&id)
                .is_some_and(|w| w.stackable != gear)
                || gear && (!gear::validated(world, id) || enchanted_spare(bot, id))
                || !bot.can_receive(world, id, count, !gear)
            {
                if let Some(pool) = row.grade.and_then(|grade| pools.get_mut(&grade)) {
                    pool.pieces += row.amount;
                }
                continue;
            }
            if gear {
                work.consigned_gear += count as u64;
            }
            let debt = stock::consign_patch(
                actor.gnome_stock.get(&id).map(|e| e.owed),
                offer,
                row.amount,
            );
            actor.gnome_stock.insert(id, debt);
            save_entry(bot, id, debt);
            receive(world, bot, id, count);
            *held.entry(id).or_default() += row.amount;
            work.consigned_units += count as u64;
        }
        if !pools.is_empty() {
            let entries = pools
                .into_iter()
                .map(|(grade, val)| {
                    (
                        grade.as_str().to_string(),
                        json!({"at":val.at as i64,"pieces":val.pieces}),
                    )
                })
                .collect();
            bot.extra_stats
                .insert("gnomeAllowance".into(), Value::Object(entries));
        }
        for q in assortment.iter() {
            if !(1.0..=i32::MAX as f64).contains(&q.ceiling)
                || !actor.gnome_stock.contains_key(&q.self_id)
                || held.get(&q.self_id).copied().unwrap_or_default() < 1.
                || (role == SupplierRole::Crafter
                    && !(1.0..=actor.craft_level).contains(&q.recipe_level))
                || (role == SupplierRole::Spoiler
                    && q.grade > Some(stock::grade_for_level(actor.level)))
                || (q.grade.is_some() && enchanted_spare(bot, q.self_id))
            {
                continue;
            }
            if let Some(grade) = q.grade {
                shown.insert(q.group.clone());
                shown.insert(format!("{}|{}", grade.as_str(), q.group));
            }
            // The public board takes over once there is durable escrow.
            // Do not quote its units again as a direct supply order.
            if bot.afk_shop.is_some() {
                continue;
            }
            self.by_item.entry(q.self_id).or_default().push(Offer {
                id: q.self_id,
                at: (bot.loc_x, bot.loc_y, bot.loc_z),
                price: q.ceiling as i64,
                npc: 0,
                supplier: Some(bot.id),
                counter: None,
                available: held[&q.self_id] as i64,
            });
        }
    }
}

pub(super) fn craft_level(b: &BotState) -> i32 {
    let rank = b
        .profile
        .as_ref()
        .and_then(|p| p.kit.skills.iter().find(|s| s.0 == 172).map(|s| s.1));
    l2_items_core::store_craft::craft_level_for(
        true,
        rank,
        matches!(b.class_id, 56 | 57 | 118),
        b.level,
    )
}

fn role_class(b: &BotState) -> u32 {
    match b.class_id {
        117 => 55,
        118 => 57,
        class => class,
    }
}

fn supplier(b: &BotState) -> Option<SupplierRole> {
    if b.dead
        || b.afk_shop.as_ref().is_some_and(|s| {
            !b.extra_stats.contains_key("stationTrader")
                || s.store_type != 1
                || s.package_sale
                || s.city.is_some()
        })
        || l2_world_data::restart::closes_towns(b.karma)
        || b.extra_stats.contains_key("nativeCityStore")
    {
        return None;
    }
    let trader = b
        .extra_stats
        .get("stationTrader")
        .is_some_and(Value::is_object);
    let role = stock::role_of(trader, Some(role_class(b)))?;
    match role {
        SupplierRole::Crafter if has_open_craft_shop(b) => Some(role),
        SupplierRole::Trader | SupplierRole::Spoiler if b.activity == "merchant" => Some(role),
        _ => None,
    }
}

fn allowance(b: &BotState) -> BTreeMap<Grade, AllowanceEntry> {
    b.extra_stats
        .get("gnomeAllowance")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(key, raw)| {
            let grade = Grade::from_rank_str(key)?;
            let pieces = raw.get("pieces")?.as_f64()?;
            let at = raw.get("at")?.as_f64()?;
            Some((
                grade,
                AllowanceEntry {
                    pieces: pieces.max(0.),
                    at,
                },
            ))
        })
        .collect()
}

fn enchanted_spare(b: &BotState, id: u32) -> bool {
    b.profile.as_ref().is_some_and(|p| {
        p.kit
            .items
            .iter()
            .any(|it| it.self_id == id && !it.equipped && it.enchant != 0)
    })
}

pub(super) fn ledger(b: &BotState) -> Ledger {
    let Some(rows) = b.extra_stats.get("gnomeStock").and_then(Value::as_object) else {
        return Ledger::new();
    };
    rows.iter()
        .filter_map(|(k, v)| {
            let id = k.parse().ok()?;
            if matches!(id, 0 | 57 | 5789 | 5790) {
                return None;
            }
            let cost = v.get("cost")?.as_f64()?;
            let owed = v.get("owed")?.as_f64()?;
            let ceiling = v.get("ceiling").and_then(Value::as_f64).unwrap_or(cost);
            (cost >= 1. && owed >= 0. && cost.fract() == 0. && owed.fract() == 0.).then_some((
                id,
                GnomeStockEntry {
                    cost,
                    ceiling,
                    owed,
                },
            ))
        })
        .collect()
}

pub(super) fn held(b: &BotState) -> HashMap<u32, f64> {
    let mut amounts = HashMap::new();
    if let Some(p) = &b.profile {
        for item in p.kit.items.iter().filter(|it| !it.equipped) {
            *amounts.entry(item.self_id).or_default() += item.amount as f64;
        }
    }
    for edit in &b.bag.edits {
        *amounts.entry(edit.self_id).or_default() += edit.amount as f64;
    }
    // Escrow belongs to the supplier until it sells. Never charge a dealer
    // for listing an item or replenish its slot while the piece is on sale.
    if let Some(shop) = b.afk_shop.as_ref().filter(|s| s.store_type == 1) {
        for row in &shop.lines {
            *amounts.entry(row.self_id).or_default() += row.count.max(0) as f64;
        }
    }
    amounts
}

fn save_entry(bot: &mut BotState, id: u32, e: GnomeStockEntry) {
    let ledger = bot
        .extra_stats
        .entry("gnomeStock")
        .or_insert_with(|| json!({}));
    if !ledger.is_object() {
        *ledger = json!({})
    }
    ledger[id.to_string()] =
        json!({"cost":e.cost as i64,"ceiling":e.ceiling as i64,"owed":e.owed as i64});
}

fn parked(b: &BotState) -> HashMap<u32, f64> {
    b.warehouse
        .iter()
        .flat_map(|s| s.stacks.iter())
        .filter(|(id, n)| stock::is_graded_shot(**id) && **n > 0)
        .map(|(&id, &n)| (id, n as f64))
        .collect()
}

fn pay_due(b: &mut BotState, ledger: &mut Ledger, held: &HashMap<u32, f64>, work: &mut BotWork) {
    let mut total = parked(b);
    let balance = if total.is_empty() {
        held
    } else {
        for (&id, &amount) in held {
            *total.entry(id).or_default() += amount;
        }
        &total
    };
    for payment in stock::settlement(b.adena as f64, ledger, balance) {
        let debt = ledger.get_mut(&payment.self_id).expect("payment has a matching debt");
        debt.owed -= payment.units;
        b.adena -= payment.money as i64;
        work.consignment_paid += payment.money as u64;
        save_entry(b, payment.self_id, *debt);
    }
}

pub(super) fn receive(world: &LoadedWorldData, b: &mut BotState, id: u32, count: i64) {
    let w = &world.item_wire[&id];
    b.bag.push(AddItemSpec {
        self_id: id,
        amount: count,
        name: w.name.clone(),
        stackable: w.stackable,
        slot: w.slot as i32,
        enchant: 0,
    });
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn refresh_workshops(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        now: i64,
    ) {
        if config.bot_population.enabled {
            self.review_workshops();
        }
        let makers = if config.bot_population.enabled { self.bots.as_slice() } else { &[] };
        self.suppliers.orders.update(world, makers, now);
        let shops = &mut self.suppliers.workshops;
        shops.by_item.values_mut().for_each(Vec::clear);
        shops.gear.clear();
        if !config.bot_population.enabled || config.bot_population.static_shots_disabled {
            return;
        }
        shops.targets = storage::targets(&self.bots);
        let mut displayed = HashMap::<String, HashSet<String>>::new();
        for b in &mut self.bots {
            if b.activity != "merchant" && b.activity != "crafting" {
                continue;
            }
            let Some(role) = supplier(b) else { continue };
            let shown = displayed.entry(b.town.clone()).or_default();
            shops.supply(
                world,
                b,
                &mut self.work,
                now,
                shown,
                role,
                &self.suppliers.production,
            );
        }
        for (&id, rows) in &shops.by_item {
            if !stock::is_graded_shot(id)
                && let Some(price) = rows.iter().map(|q| q.price).min()
            {
                shops.gear.push((price, id));
            }
        }
        shops.gear.sort_unstable();
        for order in self.bots.iter().filter_map(|b| b.errand.as_ref()?.order()) {
            shops.claim(order);
        }
    }

    pub(super) fn buy_from_workshop(
        &mut self,
        world: &LoadedWorldData,
        buyer_idx: usize,
        order: Order,
        now: i64,
    ) -> Option<i64> {
        let seller_idx = *self.by_id.get(&order.owner)?;
        let [buyer, seller] = self.bots.get_disjoint_mut([buyer_idx, seller_idx]).ok()?;
        let id = order.id;
        let price = order.price;
        let gear = !stock::is_graded_shot(id);
        if order.counter.is_some()
            || seller.afk_shop.is_some()
            || supplier(seller).is_none()
            || gear
                && (enchanted_spare(seller, id)
                    || !gear::worth_buying(world, &self.suppliers, buyer, id, price))
            || seller.id != order.owner
            || buyer.dead
            || buyer.activity != "traveling"
            || l2_world_data::restart::closes_towns(buyer.karma)
            || distance(buyer, (seller.loc_x, seller.loc_y, seller.loc_z)) > trips::REACH
            || buyer.loc_z.abs_diff(seller.loc_z) > 300
            || price <= 0
            || !self
                .suppliers
                .workshops
                .by_item
                .get(&id)?
                .iter()
                .any(|q| q.counter.is_none() && q.supplier == Some(order.owner) && price == q.price)
        {
            return None;
        }
        let target = match order.target {
            None if gear => 1,
            Some(goal) if !gear && buyer.observing_raid.is_some() => {
                goal.saturating_sub(buyer.spare(id))
            }
            Some(_) => return None,
            None if !buyer.shot_budget.funds(id, price) => return None,
            None => {
                let missing = Need::current(buyer)?
                    .into_iter()
                    .find(|n| n.id == id)?
                    .missing;
                kit::allowed(buyer, id, price, missing)
            }
        };
        let target = target.min(order.units.unwrap_or(i64::MAX));
        let count = quantity(world, buyer, id, price, target.min(seller.spare(id)));
        let money = count.checked_mul(price)?;
        if count <= 0 || seller.adena.checked_add(money)? > i64::from(i32::MAX) {
            return None;
        }
        let mut debit = Bag::default();
        if !debit.spend(seller, id, count) {
            return None;
        }
        if gear {
            debit.edits[0].stackable = false;
            self.work.workshop_gear_trades += 1;
        }
        seller.spend_bag(debit);
        receive(world, buyer, id, count);
        buyer.adena -= money;
        wishes::paid(buyer, &mut self.work, id, money);
        seller.adena += money;
        let mut stock = ledger(seller);
        pay_due(seller, &mut stock, &held(seller), &mut self.work);
        self.work.workshop_trades += 1;
        self.work.workshop_units += count as u64;
        let (town, seller_name, buyer_id, buyer_name) = (
            seller.town.clone(),
            seller.name.clone(),
            buyer.id,
            buyer.name.clone(),
        );
        self.log_trade(
            now,
            TradeVenue::Service("workshop"),
            id,
            world.item_wire[&id].name.clone(),
            town,
            count,
            price,
            order.owner,
            seller_name,
            buyer_id,
            buyer_name,
        );
        self.link_snapshot(buyer_id);
        self.link_snapshot(order.owner);
        Some(count)
    }
}
