//! A hunter can keep heavy craft materials without repeatedly abandoning a
//! field to sell a single cheap item. Do the transfer only at a real keeper.
use super::*;
use crate::persistence::WAREHOUSE_DEPOSIT_FEE_PER_SLOT as FEE;
use crate::warehouse_limits::personal_warehouse_capacity;
use l2_items_core::eligibility::{can_deposit_item, is_warehouse_npc_talk};

#[derive(Default)]
pub(in crate::game_server::bots::living_world::economy) struct Keepers {
    points: Vec<(u32, Point)>,
    materials: HashMap<u32, f64>,
}

impl Keepers {
    pub fn build(world: &LoadedWorldData, locations: &HashMap<u32, Vec<Point>>) -> Self {
        let mut points = Vec::new();
        for (&npc, at) in locations {
            if world.npc_templates.get(&npc).is_some_and(|n| {
                is_warehouse_npc_talk(npc, &n.title)
                    && !crate::game_server::warehouse::is_freightman_npc_talk(&n.title)
            }) {
                points.extend(at.iter().copied().map(|p| (npc, p)));
            }
        }
        points.sort_unstable();
        let materials = world
            .item_wire
            .iter()
            .filter_map(|(&id, w)| {
                if !w.stackable
                    || w.mass <= 0.
                    || w.price <= 0.
                    || CRYSTAL_IDS.contains(&id)
                    || world.souls.crystals.contains_key(&id)
                    || crate::persistence::bot_storage::soul::broken(id)
                    || SEVEN_SIGNS_CURRENCY_IDS.contains(&id)
                    || matches!(id, 0 | 57 | 1419 | 5789 | 5790 | 5556..=5561)
                    || world.static_world.get_item(id)?.is_quest()
                    || world.static_world.get_item_meta(id)?.kind != "Other.Material"
                    || !can_deposit_item(
                        id,
                        1,
                        false,
                        w.class2.into(),
                        Some("Other.Material"),
                        false,
                    )
                {
                    return None;
                }
                Some((id, w.mass))
            })
            .collect();
        Self { points, materials }
    }
    pub fn valid(&self, keeper: u32, at: Point) -> bool {
        self.points.binary_search(&(keeper, at)).is_ok()
    }
    pub fn nearest(&self, b: &BotState) -> Option<(u32, Point)> {
        self.points
            .iter()
            .copied()
            .min_by_key(|&(_, at)| distance(b, at) as i64)
    }

    fn candidates<'a>(
        &'a self,
        b: &'a BotState,
        space: bool,
    ) -> impl Iterator<Item = (u32, i64, f64)> + 'a {
        b.profile
            .iter()
            .flat_map(|p| p.kit.items.iter())
            .filter_map(move |item| {
                let id = item.self_id;
                let mass = *self.materials.get(&id)?;
                if item.equipped
                    || item.enchant != 0
                    || item.amount <= 0
                    || materials::pledged(&b.extra_stats, id)
                || (b.activity == "party_companion"
                    && !crate::game_server::bots::companions::gifts::transferable(b, id, None))
                    || b.warehouse.as_ref().is_some_and(|v| v.split.contains(&id))
                    || !space && storage::available(b, id) == 0
                {
                    return None;
                }
                let units = item.amount.saturating_add(b.bag.amount(id));
                (units > 0 && units <= i64::from(i32::MAX) - storage::available(b, id)).then_some((
                    id,
                    units,
                    mass * units as f64,
                ))
            })
    }
    fn space(b: &BotState) -> bool {
        let skill = b
            .profile
            .as_ref()
            .and_then(|p| p.kit.skills.iter().find(|v| v.0 == 1371))
            .map_or(0, |v| v.1);
        b.warehouse.as_ref().map_or(0, |v| v.occupied) < personal_warehouse_capacity(b.race, skill)
    }

    fn pressure(world: &LoadedWorldData, b: &BotState) -> Option<(i64, f64, usize, f64)> {
        if b.dead
            || b.adena < FEE
            || is_seated_bot(b)
            || b.on_ambition()
            || b.clan_duty()
            || b.observing_raid.is_some()
            || l2_world_data::restart::closes_towns(b.karma)
        {
            return None;
        }
        let (slots, load, limit, max) = b.inventory_limits(world)?;
        (max > 0. && (load >= max * 0.45 || slots + 4 >= limit as i64))
            .then_some((slots, load, limit, max))
    }

    pub(in crate::game_server::bots::living_world::economy) fn local(
        &self,
        b: &BotState,
        accepts: impl Fn(Point) -> bool,
    ) -> Option<(u32, Point)> {
        self.points
            .iter()
            .copied()
            .filter(|&(_, at)| accepts(at))
            .min_by_key(|&(_, at)| distance(b, at) as i64)
    }

    pub(in crate::game_server::bots::living_world::economy) fn has_unload(
        &self,
        w: &LoadedWorldData,
        b: &BotState,
    ) -> bool {
        Self::pressure(w, b).is_some() && self.candidates(b, Self::space(b)).next().is_some()
    }

    pub(in crate::game_server::bots::living_world::economy) fn unload(
        &self,
        world: &LoadedWorldData,
        b: &mut BotState,
        work: &mut BotWork,
        market: &mut materials::Market,
    ) -> bool {
        let Some((mut slots, mut load, limit, max)) = Self::pressure(world, b) else {
            return false;
        };
        let mut goods = self.candidates(b, Self::space(b)).collect::<Vec<_>>();
        goods.sort_unstable_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        let mut moved = 0;
        for (id, n, weight) in goods {
            if (load <= max * 0.35 && slots + 12 <= limit as i64) && moved >= 4 || moved >= 12 {
                break;
            }
            if storage::move_stack(world, b, id, n, work) {
                market.consign(b, id, n);
                load -= weight;
                slots -= 1;
                moved += 1;
            }
        }
        moved > 0
    }
}

pub(super) fn start(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &mut BotState,
    work: &mut BotWork,
    now: i64,
) -> bool {
    if Keepers::pressure(world, b).is_none()
        || shops
            .keepers
            .candidates(b, Keepers::space(b))
            .next()
            .is_none()
    {
        return false;
    }
    let Some((keeper, at)) = shops.keepers.nearest(b) else {
        return false;
    };
    let Some(route) = Route::town(b, here(b), at, b.spare(SCROLL) > 0) else {
        return false;
    };
    if b.adena < route.fee().saturating_add(FEE)
        || !depart(b, at, Some(Seller::Vault { keeper }), route, now)
    {
        return false;
    }
    work.vault_trips += 1;
    true
}

pub(super) fn arrive(
    world: &LoadedWorldData,
    shops: &mut Suppliers,
    b: &mut BotState,
    keeper: u32,
    at: Point,
    work: &mut BotWork,
    now: i64,
) -> bool {
    if near(b, at)
        && shops.keepers.valid(keeper, at)
        && shops.keepers.unload(world, b, work, &mut shops.materials)
    {
        work.vault_visits += 1;
        return !boutique::visit(world, shops, b, work, now);
    }
    work.vault_misses += 1;
    leave_shop(b, now);
    false
}

#[cfg(test)]
mod tests;
