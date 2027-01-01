//! Decide whether a trip can free any inventory before paying to travel.
//! ItemDisposition's book catalog includes plain "Other" drops. In C4
//! many of these are separate objects, including each duplicate book.
use super::*;
mod retry;
pub(super) mod weapon;
use crate::{
    game_server::shop::{can_sell_item, sell_unit_price},
    persistence::ItemRecord,
};
use l2_bot_economy_core::item_disposition as rules;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Book,
    Recipe,
    Arrow,
    Material,
    Gear(u8),
}

#[derive(Clone, Copy)]
struct Lot {
    kind: Kind,
    price: i64,
    stack: bool,
}

#[derive(Default)]
pub(super) struct Clearance(HashMap<u32, Lot>);

#[derive(Clone, Copy)]
struct Keep {
    arrow: u32,
    reagent: u32,
    grade: u8,
    artisan: bool,
}

impl Keep {
    fn of(bot: &BotState) -> Option<Self> {
        let p = bot.profile.as_ref()?;
        Some(Self {
            arrow: p.ammo.arrow,
            // Cursed Bone is a material, but its owner may use it for
            // Death Spike. Only protect it while the attack is learned.
            reagent: p.tactics.attacks.iter().map(|a| a.conditions.item)
                .find(|&id| id != 0).unwrap_or(0),
            grade: rules::grade_index(Some(p.ammo.rank)),
            artisan: matches!(bot.class_id, 56 | 57 | 118),
        })
    }
    fn allows(self, kind: Kind, id: u32, pressure: bool) -> bool {
        match kind {
            Kind::Book => true,
            Kind::Arrow => self.arrow != id,
            Kind::Recipe => !self.artisan,
            Kind::Material => !self.artisan && pressure && self.reagent != id,
            Kind::Gear(grade) => grade < self.grade && pressure,
        }
    }
}

impl Clearance {
    pub(super) fn build(world: &LoadedWorldData) -> Self {
        let catalog =
            rules::ItemDispositionCatalog::new([], [], [], world.skill_books.values().copied());
        let mut rows = HashMap::new();
        for (&id, w) in &world.item_wire {
            if matches!(id, 0 | 57 | 1419 | 5789 | 5790 | 5556..=5561)
                || CRYSTAL_IDS.contains(&id)
                || SEVEN_SIGNS_CURRENCY_IDS.contains(&id)
                || rules::ENCHANT_SCROLL_IDS.contains(&id)
                || world.souls.crystals.contains_key(&id)
                || crate::persistence::bot_storage::soul::broken(id)
            {
                continue;
            }
            let Some(m) = world.static_world.get_item_meta(id) else {
                continue;
            };
            let price = sell_unit_price(world, id);
            if price <= 0 || w.class2 == 3 {
                continue;
            }
            let kind = m.kind.as_str();
            let class = if ARROW_IDS.contains(&id) {
                Kind::Arrow
            } else if catalog.is_skill_book_item(id, Some(kind), Some(&w.name), None) {
                Kind::Book
            } else if kind == "Other.Recipe" {
                Kind::Recipe
            } else if kind == "Other.Material" && w.price <= rules::NPC_LIQUIDATION_MAX_UNIT_PRICE {
                Kind::Material
            } else if rules::low_grade_gear(kind, Some(&m.rank), w.price) {
                Kind::Gear(rules::grade_index(Some(&m.rank)))
            } else {
                continue;
            };
            rows.insert(
                id,
                Lot {
                    kind: class,
                    price,
                    stack: w.stackable,
                },
            );
        }
        Self(rows)
    }

    // Same-grade gear is normally protected. At the load limit, duplicates
    // of cheap loot can block both restocking and party recruitment. With
    // an empty bow also clear spare NG armor for already equipped slots.
    fn surplus_gear(&self, b: &BotState, keep: Keep, pressure: bool) -> std::collections::HashSet<i64> {
        use crate::game_server::bots::companions::gifts::transferable;
        let mut spare = std::collections::HashSet::new();
        if !pressure {
            return spare;
        }
        let items = &b.loaded_profile().kit.items;
        let empty = b.empty_quiver();
        let mut seen = std::collections::HashSet::new();
        for row in items {
            if row.amount != 1 || row.id <= 0
                || !matches!(self.0.get(&row.self_id), Some(q) if q.kind == Kind::Gear(keep.grade))
            {
                continue;
            }
            let duplicate = !seen.insert(row.self_id);
            if !row.equipped && row.enchant == 0
                && (duplicate || (empty && keep.grade == 0 && matches!(row.slot, 6 | 8..=12)
                    && items.iter().any(|it| it.equipped && it.slot == row.slot)))
                && transferable(b, row.self_id, Some(row.id))
            {
                spare.insert(row.id);
            }
        }
        spare
    }

    fn lot(
        &self,
        row: &ItemRecord,
        keep: Keep,
        pressure: bool,
        surplus: bool,
        stats: &serde_json::Map<String, Value>,
    ) -> Option<Lot> {
        if row.equipped || row.enchant != 0 || row.id <= 0 || row.amount <= 0 {
            return None;
        }
        let q = *self.0.get(&row.self_id)?;
        if (!q.stack && row.amount != 1)
            || !(surplus || keep.allows(q.kind, row.self_id, pressure))
            || materials::pledged(stats, row.self_id)
        {
            return None;
        }
        Some(q)
    }

    /// Conservative credit for saleable stacks at the next visit.
    /// The purchase still checks the physical bag after the actual sale.
    pub(super) fn after_sale(
        &self,
        w: &LoadedWorldData,
        b: &BotState,
        slots: i64,
        load: f64,
        limit: usize,
        max: f64,
    ) -> (i64, f64) {
        if slots < rules::NPC_ONLY_CLEANUP_MIN_SLOTS as i64 && load < max * 0.45 {
            return (0, 0.);
        }
        let Some(keep) = Keep::of(b) else {
            return (0, 0.);
        };
        let pressure =
            slots >= (limit as i64 - 4).min(rules::SOLO_BAG_SLOTS as i64) || load >= max * 0.45;
        let surplus = self.surplus_gear(b, keep, pressure);
        let mut cash = i64::from(i32::MAX) - b.adena;
        let blade = blades::protected(w,b);
        let mut sold = 0;
        let mut mass = 0.;
        for row in &b.loaded_profile().kit.items {
            let Some(q) = self.lot(row, keep, pressure, surplus.contains(&row.id), &b.extra_stats) else {
                continue;
            };
            if Some(row.id) == blade || !can_sell_item(w, row) || cash < q.price {
                continue;
            }
            let held = b.reserved_bag(row.self_id);
            let amount = if q.stack { b.spare(row.self_id) } else { 1 } - held;
            if amount <= 0 || amount > cash / q.price {
                continue;
            }
            cash -= amount * q.price;
            sold += i64::from(held == 0);
            mass += w
                .item_wire
                .get(&row.self_id)
                .map_or(0., |it| it.mass.max(0.) * amount as f64);
        }
        (sold, mass)
    }

    #[cfg(test)]
    pub(super) fn sell(&self, world: &LoadedWorldData, b: &mut BotState, work: &mut BotWork) {
        self.sell_except(world, b, work, None)
    }

    // Only unused arrows and books can go to an NPC while hired.
    // Never liquidate equipment, materials or recipes on the leader's walk.
    fn companion_lot(&self, w: &LoadedWorldData, b: &BotState, row: &ItemRecord, keep: Keep) -> bool {
        self.lot(row, keep, true, false, &b.extra_stats).is_some_and(|q| {
            matches!(q.kind, Kind::Arrow | Kind::Book)
                && q.price <= i64::from(i32::MAX) - b.adena
                && (!q.stack || b.spare(row.self_id) > 0)
                && can_sell_item(w, row)
                && crate::game_server::bots::companions::gifts::transferable(b, row.self_id, None)
        })
    }

    pub(super) fn companion_goods(&self, w: &LoadedWorldData, b: &BotState) -> bool {
        let Some(keep) = Keep::of(b) else { return false };
        b.loaded_profile().kit.items.iter()
            .any(|row| self.companion_lot(w, b, row, keep))
    }

    pub(super) fn sell_companion_goods(
        &self,
        w: &LoadedWorldData,
        b: &mut BotState,
        work: &mut BotWork,
    ) -> bool {
        let Some(keep) = Keep::of(b) else { return false };
        let approved = b.loaded_profile().kit.items.iter()
            .filter(|row| self.companion_lot(w, b, row, keep))
            .map(|row| row.id)
            .collect::<std::collections::HashSet<_>>();
        let before = work.npc_sales;
        self.sell_where(w, b, work, None, Some(&approved));
        work.npc_sales > before
    }

    pub(super) fn sell_except(
        &self,
        world: &LoadedWorldData,
        b: &mut BotState,
        work: &mut BotWork,
        reserved: Option<u32>,
    ) {
        self.sell_where(world, b, work, reserved, None)
    }

    fn sell_where(
        &self,
        world: &LoadedWorldData,
        b: &mut BotState,
        work: &mut BotWork,
        reserved: Option<u32>,
        approved: Option<&std::collections::HashSet<i64>>,
    ) {
        let Some((slots, load, limit, max)) = b.inventory_limits(world) else {
            return;
        };
        if slots < rules::NPC_ONLY_CLEANUP_MIN_SLOTS as i64 && load < max * 0.45 {
            return;
        }
        let Some(keep) = Keep::of(b) else { return };
        // Already at a counter, make space for gear even for a party member.
        let pressure =
            slots >= (limit as i64 - 4).min(rules::SOLO_BAG_SLOTS as i64) || load >= max * 0.45;
        let Some(profile) = b.profile.as_deref() else { return };
        let mut sold = Bag::default();
        for row in &profile.kit.items {
            let Some(q) = self.lot(row, keep, pressure, false, &b.extra_stats) else {
                continue;
            };
            if approved.is_some_and(|ids| !ids.contains(&row.id))
                || Some(row.self_id) == reserved
                || !q.stack
                || !can_sell_item(world, row)
            {
                continue;
            }
            let id = row.self_id;
            let count =
                (b.spare(id) - b.reserved_bag(id) + sold.amount(id)).min((i64::from(i32::MAX) - b.adena) / q.price);
            if count > 0 && sold.spend(b, id, count) {
                b.adena += count * q.price;
                work.npc_sales += 1;
                work.npc_income += (count * q.price) as u64;
                if q.kind == Kind::Book {
                    work.book_sales += count as u64
                }
            }
        }
        b.spend_bag(sold);
        let surplus = self.surplus_gear(b, keep, pressure);
        let blade = blades::protected(world,b);
        let project=b.project_stock.as_deref();
        let Some(p) = b.profile.as_mut() else { return };
        p.kit.items.retain(|row| {
            let Some(q) = self.lot(
                row,
                keep,
                pressure || slots >= rules::NPC_SURPLUS_GEAR_MIN_SLOTS as i64,
                surplus.contains(&row.id),
                &b.extra_stats,
            ) else {
                return true;
            };
            if approved.is_some_and(|ids| !ids.contains(&row.id))
                || Some(row.self_id) == reserved
                || Some(row.id) == blade
                || q.stack
                || project.is_some_and(|bill|bill.contains(row.self_id))
                || q.price > i64::from(i32::MAX) - b.adena
                || !can_sell_item(world, row)
            {
                return true;
            }
            b.bag.take_object(row);
            b.adena += q.price;
            work.objects_sold += 1;
            work.npc_sales += 1;
            work.npc_income += q.price as u64;
            work.book_sales += u64::from(q.kind == Kind::Book);
            false
        });
    }
}

#[cfg(test)]
#[test]
fn liquidation_under_pressure_keeps_the_owners_attack_reagent() {
    use crate::game_server::{bots::living_world::make_bot_with_class, teleport::tests::setup_runtime};
    let (_dir, rt) = setup_runtime();
    let mut mage = make_bot_with_class(&rt.world_data, &[], &rt.store, 61, "human", 61,
        Some(64), 1000, 78, Some(13), None, None).unwrap();
    let keep = Keep::of(&mage).unwrap();
    assert!(!keep.allows(Kind::Material, 2508, true));
    assert!(keep.allows(Kind::Material, 1864, true));
    mage.profile.as_mut().unwrap().tactics.attacks.clear();
    assert!(Keep::of(&mage).unwrap().allows(Kind::Material, 2508, true));
}
