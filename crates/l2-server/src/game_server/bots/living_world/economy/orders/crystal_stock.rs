//! High-grade crystals have no unlimited shop source. Dwarves can bid
//! for one suitable unwanted piece, crystallize it using skill 248 and
//! offer the surplus after reserving their shot production inputs.
use super::*;
use crate::game_server::shop::sell_unit_price;
use l2_bot_economy_core::merchant_stock::is_graded_shot;

#[derive(Default)]
pub(in crate::game_server::bots::living_world::economy) struct Exchange {
    stock: HashMap<u32, Grade>,
    pub holds: Holds,
    needs: HashMap<(i64, u32), i64>,
}

#[derive(Default)]
struct Grade {
    price: i64,
    reserve: i64,
    offers: Vec<Lot>,
}
#[derive(Clone, Copy)]
struct Lot {
    owner: i64,
    at: Point,
    count: i64,
}

fn eligible(b: &BotState, id: u32) -> bool {
    !b.dead
        && has_open_craft_shop(b)
        && b.afk_shop.is_none()
        && matches!(b.class_id, 56 | 57 | 118)
        && production::can_recycle(b, id)
        && !l2_world_data::restart::closes_towns(b.karma)
        && !materials::pledged(&b.extra_stats, id)
}

impl Exchange {
    pub fn build(world: &LoadedWorldData) -> Self {
        let mut stock = HashMap::new();
        for id in 1459..=1462 {
            if !world.item_wire.get(&id).is_some_and(|v| v.stackable) {
                continue;
            }
            let base = sell_unit_price(world, id);
            if base <= 0 || base > i64::from(i32::MAX) / 2 {
                continue;
            }
            let charge = world
                .recipes_by_id
                .values()
                .filter(|r| is_graded_shot(r.product_id as u32))
                .flat_map(|r| r.materials.iter())
                .filter(|m| m.self_id as u32 == id)
                .map(|m| i64::from(m.amount))
                .max()
                .unwrap_or(1);
            stock.insert(
                id,
                Grade {
                    price: base * 3 / 2,
                    reserve: charge.max(1) * 8,
                    ..Default::default()
                },
            );
        }
        Self {
            stock,
            ..Default::default()
        }
    }
    pub fn clear(&mut self) {
        self.needs.clear();
        for g in self.stock.values_mut() {
            g.offers.clear();
        }
    }
    pub fn order(&mut self, b: &BotState, r: &Recipe) {
        for &(id, units) in &r.inputs {
            if id < 1460 {
                continue;
            }
            let Some(grade) = self.stock.get(&id) else {
                continue;
            };
            if eligible(b, id) {
                let target = self.needs.entry((b.id, id)).or_default();
                *target = (*target).max(units + grade.reserve);
            }
        }
    }
    pub fn advertise(&mut self, b: &BotState) {
        for (&id, g) in &mut self.stock {
            if !eligible(b, id) {
                continue;
            }
            let count = b.spare(id) - g.reserve;
            if count > 0 {
                g.offers.push(Lot {
                    owner: b.id,
                    at: (b.loc_x, b.loc_y, b.loc_z),
                    count,
                });
            }
        }
    }
    pub fn target(&self, b: i64, crystal: u32) -> i64 {
        self.needs.get(&(b, crystal)).copied().unwrap_or(0)
    }
    pub fn quote(&self, buyer: i64, crystal: u32) -> Option<(i64, i64)> {
        // The workshop quote for C is funded by the luxury exchange.
        // Only direct counter buyers (siege engineers) use the C surplus.
        if crystal < 1460 {
            return None;
        }
        let g = self.stock.get(&crystal)?;
        let units = g
            .offers
            .iter()
            .filter(|q| q.owner != buyer)
            .map(|q| (q.count - self.holds.held(crystal, q.owner)).max(0))
            .sum::<i64>();
        (units > 0).then_some((units, g.price))
    }
    pub fn claim(&self, buyer: i64, item: u32, mut n: i64, claims: &mut Vec<Claim>) -> Option<()> {
        let mut lots: Vec<_> = self
            .stock
            .get(&item)?
            .offers
            .iter()
            .filter(|q| q.owner != buyer)
            .map(|q| (q.count - self.holds.held(item, q.owner), q.owner))
            .filter(|(n, _)| *n > 0)
            .collect();
        lots.sort_unstable_by_key(|&(count, owner)| (std::cmp::Reverse(count), owner));
        for (count, owner) in lots {
            let units = count.min(n);
            claims.push(Claim { item, owner, units });
            n -= units;
            if n == 0 {
                return Some(());
            }
        }
        None
    }
    pub fn counter(&self, buyer: i64, id: u32, count: i64) -> Option<(i64, Point, i64, i64)> {
        let g = self.stock.get(&id)?;
        let q = g
            .offers
            .iter()
            .filter(|q| q.owner != buyer)
            .map(|q| Lot {
                count: q.count - self.holds.held(id, q.owner),
                ..*q
            })
            .filter(|q| q.count > 0)
            .max_by_key(|q| (q.count, std::cmp::Reverse(q.owner)))?;
        Some((q.owner, q.at, count.min(q.count), g.price))
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world::economy) fn trade_crystals(
        &mut self,
        world: &LoadedWorldData,
        idx: usize,
        id: u32,
        owner: i64,
        n: i64,
        price: i64,
        now: i64,
    ) -> Option<i64> {
        let slot = *self.by_id.get(&owner)?;
        let [buyer, maker] = self.bots.get_disjoint_mut([idx, slot]).ok()?;
        let fee = n.checked_mul(price)?;
        if n < 1
            || price < 1
            || fee > gear::budget(&self.suppliers, buyer)?
            || buyer.dead
            || is_seated_bot(buyer)
            || !eligible(maker, id)
            || !trips::near(buyer, (maker.loc_x, maker.loc_y, maker.loc_z))
            || maker.adena.checked_add(fee)? > i64::from(i32::MAX)
            || quantity(world, buyer, id, price, n) != n
        {
            return None;
        }
        let g = self.suppliers.orders.crystals.stock.get_mut(&id)?;
        let held = self.suppliers.orders.crystals.holds.held(id, owner);
        let lot = g.offers.iter_mut().find(|q| q.owner == owner)?;
        if price != g.price
            || lot.count - held < n
            || maker.spare(id) - g.reserve - held < n
            || lot.at != (maker.loc_x, maker.loc_y, maker.loc_z)
        {
            return None;
        }
        let mut debit = Bag::default();
        if !debit.spend(maker, id, n) {
            return None;
        }
        maker.spend_bag(debit);
        lot.count -= n;
        buyer.adena -= fee;
        maker.adena += fee;
        consignment::receive(world, buyer, id, n);
        let (who, nick, town, clerk) = (
            buyer.id,
            buyer.name.clone(),
            buyer.town.clone(),
            maker.name.clone(),
        );
        self.log_trade(
            now,
            TradeVenue::Service("crystal"),
            id,
            world.item_wire[&id].name.clone(),
            town,
            n,
            price,
            owner,
            clerk,
            who,
            nick,
        );
        self.work.crystal_sales += 1;
        self.work.crystal_units += n as u64;
        self.work.crystal_revenue += fee as u64;
        self.link_snapshot(owner);
        self.link_snapshot(who);
        Some(fee)
    }
}
