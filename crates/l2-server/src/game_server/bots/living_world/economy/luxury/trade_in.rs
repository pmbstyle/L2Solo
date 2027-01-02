//! The station quotes the equipped D items but leaves them usable until
//! the boutique can exchange the exact objects and crystal balance together.
use super::*;
use crate::game_server::bots::companions::gifts;
use crate::persistence::{
    ItemRecord,
    bot_storage::trade_in::{Upgrade, Worn},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::game_server::bots::living_world::economy) struct Trade {
    source: Worn,
    legs: Option<Worn>,
    pub personal: bool,
}

pub(in crate::game_server::bots::living_world::economy) struct Quote {
    pub trade: Trade,
    slot: i32,
    gross: i64,
    pub net: i64,
    pub mass: f64,
}

pub(in crate::game_server::bots::living_world::economy) fn quote(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    fit: &gear::Fitting,
    target: u32,
) -> Option<Quote> {
    let personal = production::can_recycle(b, CRYSTAL_D);
    if (!personal && shops.boutique.station.is_none())
        || b.bag.upgrade.is_some()
        || !b.bag.unseals.is_empty()
        || b.extra_stats.contains_key("nativeOrderItem")
    {
        return None;
    }
    let (slot, object, pants) = fit.displaced(target)?;
    let items = &b.profile.as_ref()?.kit.items;
    let mut gross = 0;
    let mut net = 0;
    let mut mass = 0.;
    let mut value = |object| {
        let row = items.iter().find(|i| i.id == object)?;
        let id = row.self_id;
        let scrap = shops.production.scrap.get(&id)?;
        if object <= 0
            || !row.equipped
            || row.amount != 1
            || row.enchant != 0
            || scrap.crystal != CRYSTAL_D
            || b.bag.amount(id) != 0
            || !gear::validated(world, id)
            || !gifts::transferable(b, id, Some(object))
            || b.project_stock
                .as_deref()
                .is_some_and(|bill| bill.contains(id))
            || b.reserved_bag(id) > 0
            || materials::pledged(&b.extra_stats, id)
        {
            return None;
        }
        gross += scrap.yield_count;
        net += if personal {
            scrap.yield_count
        } else {
            crate::game_server::crystal_station::net(scrap.yield_count)
        };
        mass += world.item_wire.get(&id)?.mass;
        Some(Worn {
            object,
            item: id,
            slot: row.slot,
        })
    };
    let source = value(object)?;
    let legs = match pants {
        Some(id) => Some(value(id)?),
        None => None,
    };
    (net > 0).then_some(Quote {
        trade: Trade {
            source,
            legs,
            personal,
        },
        slot,
        gross,
        net,
        mass,
    })
}

impl Quote {
    pub(in crate::game_server::bots::living_world::economy) fn exchange(
        self,
        w: &LoadedWorldData,
        b: &mut BotState,
        work: &mut BotWork,
        product: Product,
    ) -> Option<()> {
        let wire = w.item_wire.get(&product.id)?;
        let held = b.spare(CRYSTAL_D);
        let change = self.net - product.cost;
        let (slots, load, limit, max) = b.inventory_limits(w)?;
        let final_slots =
            slots - i64::from(self.trade.legs.is_some()) + i64::from(held == 0 && change > 0);
        let final_mass =
            load - self.mass + wire.mass + w.item_wire.get(&CRYSTAL_D)?.mass * change as f64;
        if held >= product.cost
            || held + change < 0
            || held + change > i64::from(i32::MAX)
            || final_slots > limit as i64
            || final_mass >= max * 0.5
        {
            return None;
        }
        let upgrade = Upgrade {
            source: self.trade.source,
            legs: self.trade.legs,
            shield: None,
            result: ItemRecord {
                id: self.trade.source.object,
                self_id: product.id,
                slot: self.slot,
                equipped: true,
                name: wire.name.clone(),
                class1: wire.class1,
                class2: wire.class2,
                amount: 1,
                enchant: 0,
            },
        };
        let mut debit = Bag::default();
        if change < 0 && !debit.spend(b, CRYSTAL_D, -change) {
            return None;
        }
        upgrade.project(&mut b.profile.as_mut()?.kit.items);
        b.bag.upgrade = Some(Box::new(upgrade));
        if change > 0 {
            consignment::receive(w, b, CRYSTAL_D, change);
        } else {
            b.spend_bag(debit);
        }
        work.luxury_crystals += self.net as u64;
        work.luxury_fees += (self.gross - self.net) as u64;
        work.recycled_pieces += 1 + u64::from(self.trade.legs.is_some());
        work.crystals_made += self.net as u64;
        Some(())
    }
}
