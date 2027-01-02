//! Price real C4 combinations. Autonomous hunters can keep the first D
//! sword equipped until the smith replaces it with the completed pair.
use crate::persistence::bot_storage::trade_in::Worn;
use l2_items_core::paperdoll::SLOT_WEAPON;
mod path;
use super::luxury::{CRYSTAL_D, Order, Plan, Product, Stage};
use super::*;
use l2_items_core::dual_swords::{COMBINATIONS, STATIONS};
pub(super) use path::{future_dualist, ingredient, protected};

#[derive(Clone, Copy, Debug)]
pub(super) struct Recipe {
    pub id: u32,
    pub smith: u32,
    pub at: Point,
    pub swords: [u32; 2],
    pub rank: i32,
}
#[derive(Default)]
pub(super) struct Forges {
    pub rows: Vec<Recipe>,
    weapons: HashMap<u32, Offer>,
    // First blade -> cheapest compatible D partner in the armory.
    partners: HashMap<u32, i64>,
    cheapest_pair: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Bag,
    Armory,
    Luxury,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Batch {
    pub recipe: Recipe,
    pub quote: Product,
    pub source: Source,
    pub need: [u32; 2],
    pub owned: [i64; 2],
    pub worn: Option<Worn>,
}

impl Batch {
    pub fn fits(&self, world: &LoadedWorldData, b: &BotState) -> bool {
        let Some((slots, load, limit, max)) = b.inventory_limits(world) else {
            return false;
        };
        let mut mass = load;
        let mut n = slots;
        for &id in &self.need {
            if id > 0 {
                n += 1;
                mass += world.item_wire[&id].mass;
            }
        }
        n <= limit as i64 && mass < max * 0.5
    }

    pub fn matches(&self, order: Order) -> bool {
        self.quote.id == order.target
            && self.quote.npc == order.npc
            && self.quote.cost == order.cost
            && self.worn == order.worn
    }
}

impl Forges {
    pub fn build(
        world: &LoadedWorldData,
        locations: &HashMap<u32, Vec<Point>>,
        towns: &HashMap<&'static str, Town>,
    ) -> Self {
        let mut result = Self::default();
        for combo in COMBINATIONS {
            let id = combo.product_id as u32;
            let swords = [combo.left_id as u32, combo.right_id as u32];
            let Some(s) = STATIONS.iter().find(|s| s.key == combo.station_key) else {
                continue;
            };
            let smith = s.npc_id as u32;
            let Some(&at) = locations.get(&smith).and_then(|p| p.iter().min()) else {
                continue;
            };
            let Some(meta) = world.static_world.get_item_meta(id) else {
                continue;
            };
            if meta.kind != "Weapon.Dual"
                || ![id, swords[0], swords[1]]
                    .iter()
                    .all(|&i| world.item_wire.contains_key(&i) && gear::validated(world, i))
            {
                continue;
            }
            let rank = l2_bot_ops_core::bot_roles::rank_index(shots::normalize_rank(&meta.rank));
            if rank <= 0 {
                continue;
            }
            result.rows.push(Recipe {
                id,
                smith,
                at,
                swords,
                rank,
            });
            for sword in swords {
                if let Some(q) = towns
                    .get("Giran")
                    .and_then(|t| t.gear.iter().find(|q| q.id == sword))
                {
                    result.weapons.insert(sword, *q);
                }
            }
        }
        result.index_partners(world);
        result
    }

    pub fn batch(&self, b: &BotState, booth: &luxury::Boutique, id: u32) -> Option<Batch> {
        let r = *self.rows.iter().find(|p| p.id == id)?;
        self.inputs(b, booth, r, None)
    }

    pub fn autonomous(
        &self,
        b: &BotState,
        booth: &luxury::Boutique,
        order: Order,
    ) -> Option<Batch> {
        let r = *self.rows.iter().find(|p| p.id == order.target)?;
        let blade = order.worn.and_then(|_| self.worn(b));
        self.inputs(b, booth, r, blade)
    }

    pub fn components(b: &BotState, r: Recipe) -> Option<([i64; 2], [u32; 2])> {
        let items = &b.profile.as_ref()?.kit.items;
        let mut owned = [0; 2];
        let mut need = [0; 2];
        for (n, &id) in r.swords.iter().enumerate() {
            if let Some(item) = items
                .iter()
                .filter(|i| {
                    i.self_id == id
                        && i.id > 0
                        && i.id != owned[0]
                        && !i.equipped
                        && !materials::pledged(&b.extra_stats, id)
                        && !b
                            .project_stock
                            .as_deref()
                            .is_some_and(|bill| bill.contains(id))
                        && b.reserved_bag(id) == 0
                        && i.enchant == 0
                        && i.amount == 1
                        && crate::game_server::bots::companions::gifts::transferable(
                            b,
                            id,
                            Some(i.id),
                        )
                })
                .min_by_key(|i| i.id)
            {
                owned[n] = item.id;
                continue;
            }
            need[n] = id;
        }
        Some((owned, need))
    }

    fn inputs(
        &self,
        b: &BotState,
        booth: &luxury::Boutique,
        r: Recipe,
        blade: Option<Worn>,
    ) -> Option<Batch> {
        let (mut owned, mut need) = Self::components(b, r)?;
        let worn = blade.filter(|s| r.rank == 2 && r.swords.contains(&s.item));
        if let Some(s) = worn {
            // Repeated template IDs still require two distinct objects.
            let index = need
                .iter()
                .position(|&id| id == s.item)
                .or_else(|| r.swords.iter().position(|&id| id == s.item))?;
            owned[index] = s.object;
            need[index] = 0;
        }
        let mut quote = Product {
            id: r.id,
            npc: r.smith,
            at: r.at,
            cost: 0,
        };
        let mut source = Source::Bag;
        for &id in need.iter().filter(|&&id| id > 0) {
            let (from, price, npc, at) = if let Some(q) = self.weapons.get(&id) {
                (Source::Armory, q.price, q.npc, q.at)
            } else {
                let q = booth.products.iter().find(|q| q.id == id)?;
                (Source::Luxury, q.cost, q.npc, q.at)
            };
            if source != Source::Bag && (from != source || npc != quote.npc || at != quote.at) {
                return None;
            }
            source = from;
            quote.cost = quote.cost.checked_add(price)?;
            quote.npc = npc;
            quote.at = at;
        }
        Some(Batch {
            recipe: r,
            quote,
            source,
            need,
            owned,
            worn,
        })
    }

    pub fn plan(
        &self,
        world: &LoadedWorldData,
        shops: &Suppliers,
        b: &BotState,
        fit: &gear::Fitting,
        funds: i64,
    ) -> Option<Plan> {
        let (rank, cap) = fit.dual_gap()?;
        let funds = funds.min(
            b.adena
                .saturating_sub(funding::clan_credit(b).ceil() as i64),
        );
        let (slots, load, limit, max) = b.inventory_limits(world)?;
        let space = surplus::weapon::Space::new(world, shops, b)?;
        let blade = self.worn(b);
        let saving = self.reserve(b) > 0;
        let mut best = None;
        let mut score = (i32::MIN, i64::MIN, f64::NEG_INFINITY, 0);
        for &r in &self.rows {
            if r.rank > cap || r.rank <= rank || (saving && r.rank < 2) {
                continue;
            }
            let Some(batch) = self.inputs(b, &shops.boutique, r, blade) else {
                continue;
            };
            let blocked = if batch.source == Source::Armory {
                space.plan(&batch.need).is_none()
            } else {
                !batch.fits(world, b)
            };
            if blocked {
                continue;
            }
            let Some(gain) = fit.gain(r.id) else {
                continue;
            };
            let q = batch.quote;
            let (stage, pay, at) = match batch.source {
                Source::Bag => (Stage::Forge, 0, q.at),
                Source::Armory => (Stage::Blades, q.cost, q.at),
                Source::Luxury => {
                    let missing = q.cost - b.spare(CRYSTAL_D);
                    if missing <= 0 {
                        (Stage::Exchange, 0, q.at)
                    } else {
                        let Some(v) = shops.boutique.funding(
                            b,
                            missing,
                            limit as i64 - slots,
                            (max * 0.5).ceil() - 1. - load,
                        ) else {
                            continue;
                        };
                        v
                    }
                }
            };
            if pay > funds {
                continue;
            }
            let Some(route) = routes::Route::town(
                b,
                (b.loc_x, b.loc_y, b.loc_z),
                at,
                b.spare(routes::SCROLL) > 0,
            ) else {
                continue;
            };
            let mut spend = pay.saturating_add(route.fee());
            if batch.source != Source::Bag {
                let Some(last) = routes::Route::town(b, q.at, r.at, false) else {
                    continue;
                };
                spend = spend.saturating_add(last.fee());
            }
            let value = (r.rank, -spend, gain, -(r.id as i64));
            if spend > funds || value <= score {
                continue;
            }
            score = value;
            best = Some(Plan {
                order: Order {
                    target: r.id,
                    npc: q.npc,
                    cost: q.cost,
                    stage,
                    forge: true,
                    trade: None,
                    worn: batch.worn,
                },
                at,
                route,
                spend,
            });
        }
        best
    }
}
