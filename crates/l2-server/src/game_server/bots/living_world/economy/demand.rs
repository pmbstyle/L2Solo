//! A material sale is a priced errand too. The buyer either has a funded
//! AFK order or a workshop with current recipe demand. Reserve demand for
//! routing only. All custody changes occur at the shop.
use super::production::{Input, Workshop};
use super::*;
use crate::game_server::shop::{can_sell_item, sell_unit_price};
use crate::persistence::stalls::Delivery;
use l2_bot_economy_core::merchant_stock as stock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Bid {
    buyer: i64,
    #[serde(default)]
    purpose: Input,
    pub(super) id: u32,
    price: i64,
    units: i64,
    pub(super) at: Point,
    // Absent on a direct workshop purchase.
    counter: Option<(i64, u64, i64)>,
}

#[derive(Default)]
pub(super) struct Board {
    by_item: HashMap<u32, Vec<Bid>>,
    receiving: HashMap<i64, Receiving>,
    recipes: HashMap<i32, Vec<stock::BidRecipe>>,
}

/// Forecast shared by all open lines at one station. A quote for recycling
/// is per crystal, while the seller brings a whole item. Compare the complete
/// price and the larger of input and output loads before dispatching a courier.
/// Real custody still checks the exact wallet and inventory at the counter.
struct Receiving {
    funds: i64,
    mass: f64,
    slots: i64,
    stocked: HashSet<u32>,
}

impl Receiving {
    fn new(world: &LoadedWorldData, b: &BotState) -> Option<Self> {
        let (slots, load, limit, cap) = b.inventory_limits(world)?;
        let mut stocked = HashSet::new();
        for row in &b.profile.as_ref()?.kit.items {
            if row.amount.saturating_add(b.bag.amount(row.self_id)) > 0 {
                stocked.insert(row.self_id);
            }
        }
        for stack in &b.bag.edits {
            if stack.amount > 0 {
                stocked.insert(stack.self_id);
            }
        }
        Some(Self {
            funds: b.adena,
            mass: ((cap * 0.5).ceil() - 1. - load).max(0.),
            slots: (limit as i64 - slots).max(0),
            stocked,
        })
    }

    fn cost(
        &self,
        world: &LoadedWorldData,
        shop: &Workshop,
        bid: Bid,
    ) -> Option<(i64, f64, i64, u32)> {
        let price = bid.price_for(shop).filter(|p| *p > 0)?;
        let input = world.item_wire.get(&bid.id)?;
        let mut mass = input.mass.max(0.);
        let mut extra = i64::from(!input.stackable || !self.stocked.contains(&bid.id));
        if let Input::Recycle(crystal) = bid.purpose {
            let yield_count = shop.scrap.get(&bid.id)?.yield_count;
            mass = mass.max(world.item_wire.get(&crystal)?.mass * yield_count as f64);
            extra = extra.max(i64::from(!self.stocked.contains(&crystal)));
        }
        Some((price, mass, extra, bid.market()))
    }

    fn limit(&self, world: &LoadedWorldData, shop: &Workshop, bid: Bid) -> i64 {
        let Some((price, mass, extra, _)) = self.cost(world, shop, bid) else {
            return 0;
        };
        if extra > self.slots {
            return 0;
        }
        let n = bid.units.min(self.funds / price);
        if mass > 0. {
            n.min((self.mass / mass).floor() as i64)
        } else {
            n
        }
    }

    fn reserve(&mut self, world: &LoadedWorldData, shop: &Workshop, bid: Bid) {
        let Some((price, mass, extra, id)) = self.cost(world, shop, bid) else {
            return;
        };
        let n = bid.units.max(0);
        self.funds = self.funds.saturating_sub(price.saturating_mul(n)).max(0);
        if !matches!(bid.purpose, Input::Learn(_)) {
            self.slots = (self.slots - extra).max(0);
            self.mass = (self.mass - mass * n as f64).max(0.);
            self.stocked.insert(id);
        }
    }
}

impl Bid {
    fn market(self) -> u32 {
        if let Input::Recycle(crystal) = self.purpose {
            crystal
        } else {
            self.id
        }
    }
    fn price_for(self, shop: &Workshop) -> Option<i64> {
        match self.purpose {
            Input::Recycle(crystal) => {
                let rule = shop.scrap.get(&self.id)?;
                if rule.crystal != crystal {
                    return None;
                }
                self.price.checked_mul(rule.yield_count)
            }
            _ => Some(self.price),
        }
    }
}

fn material(world: &LoadedWorldData, id: u32) -> bool {
    !matches!(id, 0 | 57 | 1419 | 5789 | 5790 | 5556..=5561)
        && !SEVEN_SIGNS_CURRENCY_IDS.contains(&id)
        && world.item_wire.get(&id).is_some_and(|w| w.stackable)
        && world
            .static_world
            .get_item_meta(id)
            .is_some_and(|m| m.kind.starts_with("Other.Material"))
}

pub(super) fn source(
    world: &LoadedWorldData,
    b: &BotState,
    id: u32,
    purpose: Input,
) -> Option<(i64, i64)> {
    if purpose == Input::Ore && matches!(id, 1785 | 3031) && b.spare(id) > 0 {
        return Some((0, b.spare(id)));
    }
    if (purpose == Input::Material && !material(world, id))
        || materials::pledged(&b.extra_stats, id)
        || (b.bag.amount(id) < 0 || b.bag.amount(id) > 0 && purpose == Input::Material)
    {
        return None;
    }
    let item = b
        .profile
        .as_ref()?
        .kit
        .items
        .iter()
        .filter(|it| {
            it.id > 0
                && it.self_id == id
                && it.enchant == 0
                && !it.equipped
                && it.amount > 0
                && can_sell_item(world, it)
                && (!matches!(purpose, Input::Recycle(_))
                    || b.spare_equipment(world, it)
                        && crate::game_server::bots::companions::gifts::transferable(
                            b,
                            id,
                            Some(it.id),
                        ))
        })
        .max_by_key(|it| it.amount)?;
    let free = item.amount.saturating_sub(b.reserved_bag(id));
    (free > 0).then_some((item.id, free))
}

impl Board {
    /// ItemDisposition.buyersOf reads type 3 purchase orders. A workshop
    /// demand forecast cannot make an unsuccessful sale worth retrying.
    pub(super) fn buyers(&self, owner: i64, item: u32, buyback: i64) -> [i64; 2] {
        let mut best = 0;
        let mut units = 0_i64;
        if let Some(rows) = self.by_item.get(&item) {
            for q in rows {
                if q.counter.is_some() && q.buyer != owner && q.price > buyback && q.units > 0 {
                    best = best.max(q.price);
                    units = units.saturating_add(q.units);
                }
            }
        }
        [best, units]
    }

    #[cfg(test)]
    pub(super) fn materials(&self) -> impl Iterator<Item = u32> + '_ {
        self.by_item.keys().copied()
    }

    pub(super) fn publish(
        &mut self,
        world: &LoadedWorldData,
        b: &BotState,
        id: u32,
        units: i64,
        price: i64,
        counter: Option<(i64, u64, i64)>,
    ) {
        if !material(world, id)
            || price <= sell_unit_price(world, id)
            || units < 1
            || price > i64::from(i32::MAX)
        {
            return;
        }
        self.by_item.entry(id).or_default().push(Bid {
            buyer: b.id,
            purpose: Input::Material,
            id,
            price,
            units,
            at: (b.loc_x, b.loc_y, b.loc_z),
            counter,
        });
    }

    fn dispatch(&self, world: &LoadedWorldData, shop: &Workshop, bid: Bid) -> i64 {
        if bid.counter.is_some() {
            return bid.units;
        }
        self.receiving
            .get(&bid.buyer)
            .map_or(0, |r| r.limit(world, shop, bid))
    }

    pub(super) fn claim(&mut self, world: &LoadedWorldData, shop: &Workshop, bid: Bid) {
        // An escrow shop increments its revision on *every* sale, including
        // a partial fill of another line. Send only one courier per revision.
        if let Some((shop, rev, _)) = bid.counter {
            for q in self.by_item.values_mut().flatten().filter(|q| {
                q.buyer == bid.buyer && q.counter.is_some_and(|(a, b, _)| a == shop && b == rev)
            }) {
                q.units = 0
            }
            return;
        }
        if let Some(room) = self.receiving.get_mut(&bid.buyer) {
            room.reserve(world, shop, bid);
        }
        if let Some(row) = self.by_item.get_mut(&bid.market()).and_then(|rows| {
            rows.iter_mut().find(|q| {
                q.buyer == bid.buyer
                    && q.counter == bid.counter
                    && q.purpose == bid.purpose
                    && q.price == bid.price
            })
        }) {
            row.units = row.units.saturating_sub(bid.units.max(0)).max(0);
        }
    }

    /// A hunter already visiting an NPC can carry a paid parcel to a
    /// nearby station. Failed delivery leaves the ore in the hunter's bag.
    pub(super) fn pickup(
        &mut self,
        world: &LoadedWorldData,
        b: &mut BotState,
        work: &mut BotWork,
        offers: &[Offer],
        shop: &Workshop,
    ) -> Option<Bid> {
        if b.dead
            || b.phase != "cold"
            || b.observing_raid.is_some()
            || b.activity != "traveling"
            || is_seated_bot(b)
            || l2_world_data::restart::closes_towns(b.karma)
        {
            return None;
        }
        let mut best = None;
        let mut score = 0;
        for &offer in offers {
            if distance(b, offer.at) > trips::REACH || b.loc_z.abs_diff(offer.at.2) > 300 {
                continue;
            }
            let Some(orders) = self.by_item.get(&offer.id) else {
                continue;
            };
            let available = quantity(
                world,
                b,
                offer.id,
                offer.price,
                (b.adena / 2) / offer.price.max(1),
            );
            if available < 1 {
                continue;
            }
            for &q in orders {
                if q.purpose != Input::Ore
                    || q.buyer == b.id
                    || q.units <= 0
                    || q.price <= offer.price
                    || distance(b, q.at) > 12_000.
                {
                    continue;
                }
                let units = available.min(self.dispatch(world, shop, q));
                let net = units * (q.price - offer.price);
                if b.adena.saturating_add(net) > i64::from(i32::MAX) {
                    continue;
                }
                let rank = net * 1000 / (1000 + distance(b, q.at) as i64);
                if rank > score {
                    best = Some((offer, Bid { units, ..q }));
                    score = rank
                }
            }
        }
        let (offer, bid) = best?;
        if purchase(world, b, work, offer, bid.units) == 0 {
            return None;
        }
        self.claim(world, shop, bid);
        work.ore_pickups += 1;
        Some(bid)
    }

    pub(super) fn delivery(
        &self,
        world: &LoadedWorldData,
        s: &BotState,
        factory: &Workshop,
        local: bool,
    ) -> Option<(Bid, Point, routes::Route)> {
        if self.by_item.is_empty()
            || s.dead
            || s.activity != if local { "traveling" } else { "hunting" }
            || s.phase != "cold"
            || s.observing_raid.is_some()
            || !local && s.kill_progress > 0.
            || is_seated_bot(s)
            || !local && s.hunt.as_ref().is_some_and(|m| m.engaged())
            || matches!(s.class_id, 56 | 57 | 118)
            || l2_world_data::restart::closes_towns(s.karma)
        {
            return None;
        }
        let from = (s.loc_x, s.loc_y, s.loc_z);
        let mut best = None;
        let mut surplus = 0;
        for item in &s.profile.as_ref()?.kit.items {
            let id = item.self_id;
            let key = factory.scrap.get(&id).map_or(id, |g| g.crystal);
            let Some(rows) = self.by_item.get(&key) else {
                continue;
            };
            let Some((_, n)) = source(world, s, id, rows.first()?.purpose) else {
                continue;
            };
            let baseline = sell_unit_price(world, id);
            for row in rows {
                if row.units <= 0 || row.buyer == s.id {
                    continue;
                }
                if local && (row.counter.is_some() || distance(s, row.at) > 12000.) {
                    continue;
                }
                let q = Bid { id, ..*row };
                let Some(price) = q
                    .price_for(factory)
                    .filter(|v| *v > baseline && *v <= i64::from(i32::MAX))
                else {
                    continue;
                };
                let units = n
                    .min(self.dispatch(world, factory, q))
                    .min((i64::from(i32::MAX) - s.adena) / price);
                let gain = units.saturating_mul(price - baseline);
                if gain <= surplus {
                    continue;
                }
                let trip = if local {
                    routes::Route {
                        via: None,
                        duration: routes::run(s, from, q.at).max(500),
                    }
                } else if let Some(trip) =
                    routes::Route::town(s, from, q.at, s.spare(routes::SCROLL) > 0)
                {
                    trip
                } else {
                    continue;
                };
                let fee = trip.fee()
                    + if trip.scroll() {
                        sell_unit_price(world, routes::SCROLL)
                    } else {
                        0
                    };
                if gain > surplus + fee && (local || trip.duration <= 60000 || gain - fee >= 1000) {
                    surplus = gain - fee;
                    best = Some((Bid { units, ..q }, q.at, trip))
                }
            }
        }
        best
    }
}

impl LivingWorld {
    pub(super) fn wait_for_delivery(&mut self, idx: usize, bid: Bid, now: i64) -> bool {
        if bid.counter.is_none() {
            return false;
        }
        self.finish_checkpoint(false);
        let s = &self.bots[idx];
        if !s
            .errand
            .as_ref()
            .is_some_and(|t| now <= t.due.saturating_add(30_000))
        {
            return false;
        }
        let Some(&slot) = self.by_id.get(&bid.buyer) else {
            return false;
        };
        let buyer = &self.bots[slot];
        self.receipt.is_some()
            || [s, buyer]
                .iter()
                .any(|b| !b.bag.is_empty() || self.atomic_rows.contains_key(&b.id))
    }

    pub(in crate::game_server::bots::living_world) fn rebuild_bids(
        &mut self,
        world: &LoadedWorldData,
        cfg: &SimulationConfig,
    ) {
        let board = &mut self.suppliers.bids;
        board.by_item.clear();
        board.receiving.clear();
        if !cfg.bot_population.enabled {
            return;
        }
        let mut wanted = HashSet::new();
        for b in &self.bots {
            if let Some(o) = b.errand.as_ref().and_then(|t| t.order()) {
                wanted.insert(o.id);
            }
            let Some(s) = b.afk_shop.as_ref() else {
                continue;
            };
            if b.activity != "merchant"
                || s.store_type != 3
                || b.dead
                || s.city.is_some()
                || s.package_sale
                || l2_world_data::restart::closes_towns(b.karma)
            {
                continue;
            }
            for line in &s.lines {
                if line.count < 1 || line.enchant != 0 || !line.stackable || line.price < 1 {
                    continue;
                }
                wanted.insert(line.self_id);
                board.publish(
                    world,
                    b,
                    line.self_id,
                    line.count.min(s.escrow_adena / line.price),
                    line.price,
                    Some((s.shop_id, s.revision, line.id)),
                );
            }
        }
        let catalog = &self.suppliers.workshops.catalog;
        for b in &self.bots {
            if b.activity != "crafting"
                || b.dead
                || !has_open_craft_shop(b)
                || b.adena <= 0
                || b.afk_shop.is_some()
                || !matches!(b.class_id, 56 | 57 | 118)
                || l2_world_data::restart::closes_towns(b.karma)
            {
                continue;
            }
            let Some(room) = Receiving::new(world, b) else {
                continue;
            };
            board.receiving.insert(b.id, room);
            let level = consignment::craft_level(b);
            let recipes = board
                .recipes
                .entry(level)
                .or_insert_with(|| catalog.bid_recipes(f64::from(level)));
            let ledger = consignment::ledger(b);
            let mut budget = b.adena;
            if !cfg.bot_population.static_shots_disabled {
                for (id, n, price, purpose) in self.suppliers.production.needs(
                    world,
                    b,
                    &self.suppliers.workshops.targets,
                    self.suppliers.towns.get(b.town.as_str()),
                    &ledger,
                ) {
                    if price <= 0 || price > budget {
                        continue;
                    }
                    let units = quantity(world, b, id, price, n.min(budget / price));
                    if units == 0 {
                        continue;
                    }
                    board.by_item.entry(id).or_default().push(Bid {
                        buyer: b.id,
                        id,
                        units,
                        price,
                        at: (b.loc_x, b.loc_y, b.loc_z),
                        counter: None,
                        purpose,
                    });
                    budget -= units * price;
                }
            }
            // A maker can also fund a piece for its own high-grade
            // recipe book when there is no shot shortage. One bid per
            // grade and one delivery at a time, at the ordinary scrap price.
            for id in 1460..=1462 {
                let target = self.suppliers.orders.crystals.target(b.id, id);
                if b.spare(id) >= target
                    || board
                        .by_item
                        .get(&id)
                        .is_some_and(|list| list.iter().any(|r| r.buyer == b.id))
                {
                    continue;
                }
                let price = sell_unit_price(world, id) * 6 / 5;
                if price <= 0 || price > budget || quantity(world, b, id, price, 1) != 1 {
                    continue;
                }
                board.by_item.entry(id).or_default().push(Bid {
                    buyer: b.id,
                    id,
                    units: 1,
                    price,
                    at: (b.loc_x, b.loc_y, b.loc_z),
                    counter: None,
                    purpose: Input::Recycle(id),
                });
                budget -= price;
            }
            let bids = catalog.material_bids_for_recipes(
                recipes,
                b.id as f64,
                &ledger,
                &wanted,
                &consignment::held(b),
            );
            let mut open = 0;
            for line in bids {
                let price = line.price as i64;
                if price <= sell_unit_price(world, line.self_id) {
                    continue;
                }
                let count = quantity(
                    world,
                    b,
                    line.self_id,
                    price,
                    (line.count as i64).min(budget / price),
                );
                if count == 0 {
                    continue;
                }
                board.publish(world, b, line.self_id, count, price, None);
                budget -= count * price;
                open += 1;
                if open == 8 || budget <= 0 {
                    break;
                }
            }
        }
        for b in &self.bots {
            if let Some(q) = b.errand.as_ref().and_then(|t| t.bid()) {
                board.claim(world, &self.suppliers.production, q);
            }
        }
    }

    pub(super) fn supply_material(
        &mut self,
        world: &LoadedWorldData,
        store: Option<&Mutex<WorldStore>>,
        idx: usize,
        bid: Bid,
        now: i64,
    ) -> Result<i64, &'static str> {
        if bid.counter.is_some() {
            self.finish_checkpoint(false)
        }
        if self.changing_kit(self.bots[idx].id) || self.changing_kit(bid.buyer) {
            return Err("pending equipment");
        }
        let buyer_slot = *self.by_id.get(&bid.buyer).ok_or("buyer left")?;
        let [s, b] = self
            .bots
            .get_disjoint_mut([idx, buyer_slot])
            .map_err(|_| "invalid owner")?;
        let id = bid.id;
        let price = bid
            .price_for(&self.suppliers.production)
            .ok_or("missing price")?;
        if price <= 0 || price > i64::from(i32::MAX) {
            return Err("price");
        }
        if s.dead
            || b.dead
            || s.activity != "traveling"
            || s.observing_raid.is_some()
            || is_seated_bot(s)
            || l2_world_data::restart::closes_towns(s.karma)
            || l2_world_data::restart::closes_towns(b.karma)
        {
            return Err("unavailable");
        }
        if bid.at != (b.loc_x, b.loc_y, b.loc_z)
            || distance(s, bid.at) > trips::REACH
            || s.loc_z.abs_diff(b.loc_z) > 300
        {
            return Err("position");
        }
        if bid.units <= 0
            || price <= sell_unit_price(world, id)
            || !self
                .suppliers
                .bids
                .by_item
                .get(&bid.market())
                .ok_or("order gone")?
                .iter()
                .any(|q| {
                    q.buyer == b.id
                        && q.purpose == bid.purpose
                        && q.price == bid.price
                        && q.counter == bid.counter
                })
        {
            return Err("quote changed");
        }
        let (object, n) = source(world, s, id, bid.purpose).ok_or("inventory changed")?;
        let mut units = bid
            .units
            .min(n)
            .min((i64::from(i32::MAX) - s.adena) / price);
        if units <= 0 {
            return Err("wallet full");
        }
        if let Some((shop, revision, line)) = bid.counter {
            if b.activity != "merchant"
                || self.receipt.is_some()
                || s.phase != "cold"
                || b.phase != "cold"
                || self.atomic_rows.contains_key(&s.id)
                || self.atomic_rows.contains_key(&b.id)
                || !s.bag.is_empty()
                || !b.bag.is_empty()
            {
                return Err("shop busy");
            }
            let a = b.afk_shop.as_ref().ok_or("shop closed")?;
            if a.shop_id != shop
                || a.revision != revision
                || a.store_type != 3
                || a.city.is_some()
                || a.package_sale
            {
                return Err("revision changed");
            }
            let row = a
                .lines
                .iter()
                .find(|l| {
                    l.id == line
                        && l.self_id == id
                        && l.price == bid.price
                        && l.stackable
                        && l.enchant == 0
                })
                .ok_or("line changed")?;
            units = units.min(row.count).min(a.escrow_adena / bid.price);
            if units <= 0 || !b.can_receive(world, id, units, true) {
                return Err("capacity");
            }
            let filled = row.count == units && a.lines.iter().all(|l| l.id == line || l.count == 0);
            let delivery = Delivery {
                seller: s.id,
                wallet: s.adena,
                buyer: b.id,
                shop,
                revision,
                line,
                id,
                object,
                count: units,
                price: bid.price,
                filled,
            };
            let next = store
                .ok_or("no database")?
                .try_lock()
                .map_err(|_| "database busy")?
                .deliver_to_buy_shop(delivery, now)
                .map_err(|_| "escrow rejected")?;
            let items = &mut s
                .profile
                .as_mut()
                .expect("bot profile was loaded")
                .kit
                .items;
            let pos = items
                .iter()
                .position(|i| i.id == object)
                .expect("validated item is still in inventory");
            items[pos].amount -= units;
            items.retain(|it| it.amount > 0);
            let a = b.afk_shop.as_mut().expect("bot has an active shop");
            a.revision = next;
            a.escrow_adena -= units * bid.price;
            a.lines
                .iter_mut()
                .find(|l| l.id == line)
                .expect("accepted demand line exists")
                .count -= units;
            // The persistent buyer was invalidated by the transaction.
            if filled {
                self.shop_places.release(&format!("afk:{}", b.id));
                b.afk_shop = None;
                b.merchant_title = None;
                "resting".clone_into(&mut b.activity);
                b.activity_started_ms = now;
                reset_bot_resolve_window(b, now);
            }
            for q in self
                .suppliers
                .bids
                .by_item
                .values_mut()
                .flatten()
                .filter(|q| q.buyer == b.id)
            {
                q.units = 0;
            }
            self.work.bid_escrow_trades += 1;
        } else {
            if b.activity != "crafting"
                || !has_open_craft_shop(b)
                || b.afk_shop.is_some()
                || !matches!(b.class_id, 56 | 57 | 118)
            {
                return Err("workshop closed");
            }
            if matches!(bid.purpose, Input::Material | Input::Ore) {
                units = units.min((stock::MATERIAL_BID_UNITS as i64).saturating_sub(b.spare(id)));
            } else {
                units = units.min(1);
            }
            units = quantity(world, b, id, price, units);
            if units <= 0 {
                return Err("workshop capacity");
            }
            let mut debit = Bag::default();
            let single = if world.item_wire.get(&id).ok_or("template")?.stackable {
                if !debit.spend(s, id, units) {
                    return Err("material gone");
                }
                None
            } else {
                let items = &s.profile.as_ref().ok_or("empty kit")?.kit.items;
                Some(
                    items
                        .iter()
                        .position(|o| o.id == object && o.amount == 1)
                        .ok_or("object gone")?,
                )
            };
            match bid.purpose {
                Input::Learn(recipe) => {
                    if !self.suppliers.production.learn(b, id, recipe) {
                        return Err("recipe known");
                    }
                    self.work.recipe_purchases += 1;
                }
                Input::Recycle(crystal) => {
                    let rule = self
                        .suppliers
                        .production
                        .scrap
                        .get(&id)
                        .ok_or("scrap template")?;
                    if !production::can_recycle(b, crystal)
                        || b.spare(crystal)
                            >= self.suppliers.orders.crystals.target(b.id, crystal).max(2)
                        || !b.can_receive(world, crystal, rule.yield_count, true)
                    {
                        return Err("crystals stocked");
                    }
                    consignment::receive(world, b, crystal, rule.yield_count);
                    self.work.recycled_pieces += 1;
                    self.work.crystals_made += rule.yield_count as u64;
                }
                Input::Material | Input::Ore => {
                    if bid.purpose == Input::Ore {
                        self.work.ore_deliveries += 1
                    }
                    consignment::receive(world, b, id, units);
                }
            }
            if let Some(pos) = single {
                let item = s
                    .profile
                    .as_mut()
                    .expect("bot profile was loaded")
                    .kit
                    .items
                    .remove(pos);
                s.bag.take_object(&item);
            } else {
                s.spend_bag(debit)
            }
            b.adena -= units * price;
        }
        let total = price.checked_mul(units).ok_or("overflow")?;
        s.adena += total;
        self.work.bid_trades += 1;
        self.work.bid_units += units as u64;
        self.work.bid_paid += total as u64;
        let (sid, bid_id, town, sname, bname) =
            (s.id, b.id, b.town.clone(), s.name.clone(), b.name.clone());
        if let Some((_, revision, line)) = bid.counter {
            self.line_filled(bid_id, line, revision.saturating_add(1), now);
        }
        self.log_trade(
            now,
            if bid.counter.is_some() {
                TradeVenue::Bid(0)
            } else {
                TradeVenue::Service(match bid.purpose {
                    Input::Learn(_) => "recipe",
                    Input::Recycle(_) => "recycle",
                    Input::Ore => "ore",
                    Input::Material => "material_bid",
                })
            },
            id,
            world.item_wire[&id].name.clone(),
            town,
            units,
            price,
            sid,
            sname,
            bid_id,
            bname,
        );
        if bid.counter.is_none() {
            self.link_snapshot(sid);
            self.link_snapshot(bid_id);
        }
        Ok(units)
    }
}
