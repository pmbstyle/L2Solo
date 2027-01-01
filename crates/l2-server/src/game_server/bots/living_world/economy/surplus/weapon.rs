//! Project a funded weapon purchase without selling anything in the field.
//! At the counter we rebuild the projection from the actual inventory.
use super::*;
use std::cell::OnceCell;

#[derive(Clone, Copy)]
pub(in crate::game_server::bots::living_world::economy) struct Sale {
    object: i64,
    price: i64,
    mass: f64,
}

pub(in crate::game_server::bots::living_world::economy) struct Space<'a> {
    world: &'a LoadedWorldData,
    bot: &'a BotState,
    clearance: &'a Clearance,
    slots: i64,
    mass: f64,
    candidates: OnceCell<Vec<Sale>>,
}

impl<'a> Space<'a> {
    pub fn new(
        world: &'a LoadedWorldData,
        shops: &'a Suppliers,
        bot: &'a BotState,
    ) -> Option<Self> {
        let (slots, load, limit, max) = bot.inventory_limits(world)?;
        Some(Self {
            world,
            bot,
            clearance: &shops.clearance,
            slots: limit as i64 - slots,
            mass: (max * 0.5).ceil() - 1. - load,
            candidates: OnceCell::new(),
        })
    }

    // Only cheap, inferior NG armor. Never sell the weapon, recipe inputs,
    // player gifts held in reserve, pledged or pending objects.
    fn surplus(&self) -> Vec<Sale> {
        let b = self.bot;
        let w = self.world;
        let Some(keep) = Keep::of(b) else {
            return vec![];
        };
        let Some(fit) = gear::Fitting::new(w, b) else {
            return vec![];
        };
        let mut rows = Vec::new();
        for row in &b.loaded_profile().kit.items {
            let id = row.self_id;
            let Some(lot) = self.clearance.lot(row, keep, true, true, &b.extra_stats) else {
                continue;
            };
            if lot.kind != Kind::Gear(0)
                || lot.stack
                || row.amount != 1
                || !gear::validated(w, id)
                || !fit.obsolete_armor(row)
                || !can_sell_item(w, row)
                || b.bag.amount(id) != 0
                || b.reserved_bag(id) > 0
                || b.project_stock
                    .as_deref()
                    .is_some_and(|bill| bill.contains(id))
                || !crate::game_server::bots::companions::gifts::transferable(b, id, Some(row.id))
            {
                continue;
            }
            rows.push(Sale {
                object: row.id,
                price: lot.price,
                mass: w.item_wire[&id].mass,
            });
        }
        rows.sort_unstable_by(|a, b| b.mass.total_cmp(&a.mass).then(a.object.cmp(&b.object)));
        rows
    }

    // A zero in the recipe denotes a sword already owned. Compute the
    // candidate list at most once across all vendors and blade combinations.
    pub fn plan(&self, items: &[u32]) -> Option<&[Sale]> {
        let mut slots = self.slots;
        let mut mass = self.mass;
        for &id in items.iter().filter(|&&id| id != 0) {
            slots -= 1;
            mass -= self.world.item_wire.get(&id)?.mass;
        }
        if slots >= 0 && mass >= 0. {
            return Some(&[]);
        }
        let sales = self.candidates.get_or_init(|| self.surplus());
        let mut cash = i64::from(i32::MAX) - self.bot.adena;
        for (i, sale) in sales.iter().enumerate() {
            cash -= sale.price;
            if cash < 0 {
                return None;
            }
            slots += 1;
            mass += sale.mass;
            if slots >= 0 && mass >= 0. {
                return Some(&sales[..=i]);
            }
        }
        None
    }
}

pub(in crate::game_server::bots::living_world::economy) fn sell(
    b: &mut BotState,
    work: &mut BotWork,
    sales: &[Sale],
) {
    if sales.is_empty() {
        return;
    }
    b.profile.as_mut().expect("bot profile was loaded").kit.items.retain(|row| {
        let Some(q) = sales.iter().find(|s| s.object == row.id) else {
            return true;
        };
        b.bag.take_object(row);
        b.adena += q.price;
        work.objects_sold += 1;
        work.npc_sales += 1;
        work.npc_income += q.price as u64;
        false
    });
}
