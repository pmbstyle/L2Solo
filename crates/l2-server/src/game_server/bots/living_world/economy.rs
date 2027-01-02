//! Supply decisions use the same shop lists and prices as player purchases.
//! Compile the static list once. The mutable bot owns the wallet and pending
//! inventory deltas, so an errand needs neither a session nor a SQL query.
use super::*;
use crate::game_server::bots::loot::Bag;
use crate::persistence::AddItemSpec;
use l2_bot_economy_core::item_disposition::{ARROW_IDS, CRYSTAL_IDS, SEVEN_SIGNS_CURRENCY_IDS};
use l2_bot_ops_core::{bot_roles::is_caster_role, leveling_routes::regional_town};
use l2_bot_party_core::gear_potions::purchase_potion_self_id;
use l2_hot_combat_core::shots::{self, ShotKind};
use l2_items_core::{
    npc_shop_buy_lists,
    shop_rules::{resolve_shop_base_price, scale_npc_price},
};

type Point = (i32, i32, i32);

#[derive(Default)]
pub(super) struct Suppliers {
    next_ms: i64,
    gear_ms: i64,
    gear_window: Option<i64>,
    shot_forecast: ammo::Forecast,
    pub(super) progression_cap: u32,
    cursor: usize,
    trip_cursor: usize,
    bids: demand::Board,
    production: production::Workshop,
    boutique: luxury::Boutique,
    forges: blades::Forges,
    keepers: trips::vault::Keepers,
    mammon: Option<Point>,
    scrolls: scrolls::Exchange,
    symbols: trips::henna::Makers,
    soul_reviews: soul::Reviews,
    soul_services: trips::soul::Services,
    materials: materials::Market,
    orders: orders::Directory,
    clearance: surplus::Clearance,
    workshops: consignment::Workshops,
    audience: Box<market::wake::Audience>,
    stations: stations::Stations,
    pub(super) shots_disabled: bool,
    public: Vec<catalog::PublicStore>,
    delivery_catalog: delivery::Sources,
    vendors: market::Vendors,
    pub(super) buyers_disabled: bool,
    towns: HashMap<&'static str, Town>,
    equipment: gear::vendors::Index,
}

#[derive(Default)]
struct Town {
    supplies: HashMap<u32, Offer>,
    ores: HashMap<(u32, Point), Vec<Offer>>,
    gear: Vec<Offer>,
}

#[derive(Clone, Copy, Debug)]
struct Offer {
    id: u32,
    npc: u32,
    supplier: Option<i64>,
    counter: Option<market::Counter>,
    available: i64,
    at: Point,
    price: i64,
}

impl LivingWorld {
    pub(in crate::game_server::bots) fn rest_price(&self,item:u32)->Option<f64>{
        self.hunt_prices.price(item)
    }

    pub(in crate::game_server::bots) fn npc_price_limit(&self,item:u32)->f64{
        self.suppliers.workshops.catalog.npc_price_of(item)
    }
}

impl Suppliers {
    pub(super) fn replacement(&self, id: u32, market: &MarketCountersEngine) -> f64 {
        let ask = self.workshops.offers(id).iter()
            .filter(|q| q.available > 0 && q.price > 0)
            .map(|q| q.price).min().map(|n| n as f64);
        let median = market.item_price_evidence_readonly(id).log_median;
        self.workshops.catalog.bot_buy_price(id, ask, median, None)
    }

    pub(super) fn order_recipe_known(&self, b: &BotState, id: i32) -> bool {
        self.production.registered(b.id, id)
    }

    pub(super) fn remember_order_recipe(&mut self, member: i64, recipe: i32) {
        self.production.remember(member, recipe);
    }

    pub(super) fn nominal_sale_price(&self, owner: i64, item: u32, price: f64) -> f64 {
        let catalog = &self.workshops.catalog;
        l2_bot_economy_core::item_disposition::nominal_sale_price(
            owner, item, price, catalog.rates().adena, catalog.npc_price_of(item),
        )
    }

    pub(super) fn restore_offers(&mut self, b: &mut BotState) {
        self.materials.refresh(b);
        self.materials.restore(b);
        self.watch_purchase(b);
    }

    #[cfg(test)]
    pub(super) fn build(world: &LoadedWorldData) -> Self {
        Self::for_rates(world, &RateProfile::default())
    }

    pub(super) fn for_rates(world: &LoadedWorldData, rates: &RateProfile) -> Self {
        let mut orders = orders::Directory::build(world);
        let mut delivery_catalog = delivery::Sources::default();
        let mut vendors = market::Vendors::default();
        let mut npc_prices = HashMap::<u32, f64>::new();
        let mut towns = HashMap::<&'static str, Town>::new();
        let mut locations = HashMap::<u32, Vec<Point>>::new();
        for area in &world.npc_spawns {
            for spawn in &area.spawns {
                if spawn.total == 0 { continue; }
                locations
                    .entry(spawn.self_id)
                    .or_default()
                    .extend(spawn.coords.iter().map(|p| (p.loc_x, p.loc_y, p.loc_z)));
            }
        }
        let mut symbols = trips::henna::Makers::build(world, &locations);
        for npc in npc_shop_buy_lists::npc_ids() {
            let Some(points) = locations.get(&(npc as u32)) else {
                continue;
            };
            let list = npc_shop_buy_lists::fetch_for_npc(npc);
            for &at in points {
                let center = regional_town(at.0 as f64, at.1 as f64, at.2 as f64).town;
                // TownServiceCatalog excludes remote merchants (e.g. castle stewards).
                if (at.0 as f64 - center.loc_x).hypot(at.1 as f64 - center.loc_y) > 7500. {
                    continue;
                }
                let name = center.name;
                let town = towns.entry(name).or_default();
                for raw in &list {
                    let id = raw.self_id as u32;
                    let Some(wire) = world.item_wire.get(&id) else {
                        continue;
                    };
                    let price =
                        scale_npc_price(resolve_shop_base_price(raw.base_price, wire.price));
                    if price <= 0 {
                        continue;
                    }
                    let best = npc_prices.entry(id).or_insert(price as f64);
                    *best = best.min(price as f64);
                    let offer = Offer {
                        id,
                        npc: npc as u32,
                        supplier: None,
                        counter: None,
                        available: i64::MAX,
                        at,
                        price,
                    };
                    symbols.offer(offer);
                    delivery_catalog.add(offer);
                    vendors.add(name, offer);
                    orders.insert_shop(world, offer, name);
                    if matches!(id, 1785 | 3031) {
                        town.ores.entry((offer.npc, at)).or_default().push(offer);
                    }
                    if Self::consumable(id) {
                        let current = town.supplies.entry(id).or_insert(offer);
                        if (price, npc as u32, at) < (current.price, current.npc, current.at) {
                            *current = offer;
                        }
                    } else if !wire.stackable
                        && wire.slot != 0
                        && world.static_world.get_item_meta(id).is_some_and(|m| {
                            m.kind.starts_with("Weapon.") || m.kind.starts_with("Armor.")
                        })
                    {
                        town.gear.push(offer);
                    }
                }
            }
        }
        for t in towns.values_mut() {
            t.gear
                .sort_unstable_by_key(|q| (q.id, q.price, q.npc, q.at));
            t.gear.dedup_by_key(|q| q.id);
            t.gear.sort_unstable_by_key(|q| (q.price, q.id));
        }
        let (catalog, public) = catalog::build(world, rates, npc_prices);
        let production = production::Workshop::build(world);
        let boutique = luxury::Boutique::build(world, &locations, &towns, &production);
        Self {
            shot_forecast: ammo::Forecast::new(rates.adena),
            forges: blades::Forges::build(world, &locations, &towns),
            equipment: gear::vendors::Index::build(world, &towns),
            towns,
            boutique,
            keepers: trips::vault::Keepers::build(world, &locations),
            mammon: unsealing::station(&locations),
            soul_services: trips::soul::Services::build(world, &locations),
            public,
            delivery_catalog,
            vendors,
            clearance: surplus::Clearance::build(world),
            production,
            orders,
            materials: materials::Market::build(world, &catalog),
            symbols,
            scrolls: scrolls::Exchange::build(world, &catalog),
            workshops: consignment::Workshops::build(catalog),
            stations: stations::Stations::build(world, rates),
            ..Self::default()
        }
    }

    fn consumable(id: u32) -> bool {
        matches!(id, 736 | 1060 | 1061 | 1785 | 3031 | 1835 | 2509 | 3947)
            || ARROW_IDS.contains(&id)
    }

    fn quote(&self, bot: &BotState, id: u32) -> Option<Offer> {
        self.towns
            .get(bot.current_region.as_str())
            .and_then(|t| t.supplies.get(&id))
            .copied()
    }

    fn nearest(&self, bot: &BotState, id: u32) -> Option<Offer> {
        self.quote(bot, id).or_else(|| {
            self.towns
                .values()
                .filter_map(|town| town.supplies.get(&id).copied())
                .min_by_key(|offer| {
                    (
                        distance(bot, offer.at) as i64,
                        offer.price,
                        offer.npc,
                        offer.at,
                    )
                })
        })
    }
}

fn distance(bot: &BotState, at: Point) -> f64 {
    flat_dist(bot.loc_x as f64, bot.loc_y as f64, at.0 as f64, at.1 as f64)
}

#[derive(Debug, Clone, Copy)]
struct Need {
    id: u32,
    missing: i64,
    minimum: i64,
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn empty_quiver(&self) -> bool {
        // A removed weapon may still be in the cached combat profile until
        // the next equipment refresh. Replacing it must precede any refill.
        self.profile.as_ref().is_some_and(|p| {
            p.ammo.arrow != 0 && self.spare(p.ammo.arrow) == 0
                && p.kit.items.iter().any(|it| it.equipped && it.amount > 0 && matches!(it.slot, 7 | 14))
        })
    }
}

impl Need {
    fn current(bot: &BotState) -> Option<[Self; 4]> {
        let p = bot.profile.as_ref()?;
        let ammo = p.ammo;
        let kind = ammo::kind(bot, ammo);
        let beginner = kind
            .beginner_id()
            .filter(|id| shots::is_compatible(kind, *id, ammo.rank))
            .map_or(0, |id| bot.spare(id as u32));
        let shots = shots::shot_id_for(kind, ammo.rank) as u32;
        let shot_cost = if bot.shot_budget.skips_charges(bot) { 0 } else {
            shots::weapon_shot_cost(kind, ammo.soul, ammo.spirit) as i64
        };
        let line = |id, target: i64, floor: i64, extra: i64| {
            let owned = if id == 0 {
                target
            } else {
                bot.spare(id) + extra
            };
            Self {
                id,
                missing: (target - owned).max(0),
                minimum: (floor - owned).max(0),
            }
        };
        let arrows = line(ammo.arrow, 2000, 500, 0);
        let potion = purchase_potion_self_id(bot.level as f64) as u32;
        if let Some([shot,drink,scroll]) = kit::needs(bot, shots, potion, beginner) {
            return Some([arrows,shot,drink,scroll]);
        }
        // A migrated character can need emergency supplies before the
        // first slow review, or while the new grade is being re-priced.
        Some([
            arrows,
            line(
                shots,
                if shot_cost > 0 { 3000 } else { 0 },
                shot_cost * 100,
                beginner,
            ),
            line(purchase_potion_self_id(bot.level as f64) as u32, 15, 3, 0),
            line(736, 1, 0, 0),
        ])
    }
}

/// SurvivalFloor.loadLimit: a purchase must leave the whole bag *below* the
/// first weight penalty. Purchases are also constrained by slots and Int32.
fn quantity(world: &LoadedWorldData, bot: &BotState, id: u32, price: i64, want: i64) -> i64 {
    if price <= 0 || want <= 0 || bot.adena < price {
        return 0;
    }
    ammo::capacity(world, bot, id, want.min(bot.adena / price))
}

fn purchase(
    world: &LoadedWorldData,
    bot: &mut BotState,
    work: &mut BotWork,
    offer: Offer,
    want: i64,
) -> i64 {
    let qty = quantity(world, bot, offer.id, offer.price, want);
    if qty == 0 {
        return 0;
    }
    let wire = &world.item_wire[&offer.id];
    let payment = qty * offer.price;
    bot.bag.push(AddItemSpec {
        self_id: offer.id,
        name: wire.name.clone(),
        amount: qty,
        enchant: 0,
        slot: wire.slot as i32,
        stackable: wire.stackable,
    });
    bot.adena -= payment;
    wishes::paid(bot, work, offer.id, payment);
    work.npc_spent += payment as u64;
    work.npc_purchases += 1;
    qty
}

pub(in crate::game_server::bots) mod soul;
mod blades;
mod catalog;
pub(in crate::game_server) mod delivery;
pub(in crate::game_server) mod town_visits;
mod consignment;
mod demand;
mod expedition;
mod funding;
pub(super) use funding::clan_credit;
mod wishes;
pub(super) fn consume_gear_fee(b: &mut BotState, item: u32, fee: i64) {
    wishes::consume(b, item, fee);
}
pub(super) use wishes::restore_choice;
mod production;
mod surplus;
mod unsealing;
pub(super) use expedition::{Outfitting, Shortage, SupplyClaims};
mod gear;
mod gear_template;
pub(super) mod hunt_goals;
pub(super) use gear_template::{gear_item,readiness};
pub(super) use gear::writer::{Order as KitOrder, Outcomes as KitOutcomes};
pub(in crate::game_server::bots) use gear::GearChoice;
mod ammo;
mod kit;
pub(in crate::game_server::bots) use kit::Plan as KitPlan;
pub(super) use ammo::kind as earning_shot;
pub(super) use improvement::{death_hours, earning_terms};
pub(super) fn field_duration(b: &BotState, s: &BotSpot) -> i64 {
    routes::Route::field(b, (b.loc_x,b.loc_y,b.loc_z), (s.x,s.y,s.z)).duration
}
pub(in crate::game_server::bots) use ammo::Budget as ShotBudget;

pub(in crate::game_server::bots) use materials::Bill;

pub(in crate::game_server::bots) fn order_protected(b: &BotState, id: u32) -> bool {
    materials::pledged(&b.extra_stats, id) || b.reserved_bag(id) > 0
}

pub(super) fn order_craft_level(b: &BotState) -> i32 {
    consignment::craft_level(b)
}

pub(super) fn member_in_reach(b: &BotState, other: &BotState) -> bool {
    trips::near(b, (other.loc_x, other.loc_y, other.loc_z))
}

pub(super) use gear::transferable;
mod improvement;
mod luxury;
mod orders;
pub(super) use orders::Project;
mod market;
use market::TradeVenue;
pub(super) use market::{Economy, Listing};
mod materials;
mod scrolls;
mod prices;
mod routes;
mod stalls;
mod stations;
mod workshops;
mod storage;
pub(super) use stalls::reserved;
mod trips;
pub(in crate::game_server) use trips::finish_abilities;
pub(in crate::game_server::bots) use trips::Errand;
pub(super) use trips::{clan_supply, march, quest_supply, resume, travel_to_field, visit_plaza};

impl Suppliers {
    pub(super) fn refresh_dyes(&mut self, db: &WorldStore, now: i64) {
        self.symbols.refresh(db, now);
    }
    pub(super) fn configure_enchant(&mut self, cfg: l2_items_core::enchant_rules::EnchantConfig) {
        self.scrolls.config = cfg;
    }
}
