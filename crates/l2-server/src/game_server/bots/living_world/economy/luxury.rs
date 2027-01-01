//! BotLuxuryExchange + BotCrystallization. The C4 player multisell keeps both
//! crystal charges. The economy simulation prices bot purchases in D crystals.
use super::*;
pub(super) mod trade_in;
use l2_items_core::multisell::{ALEXANDRIA_NPC_ID, GALLADUCCI_NPC_ID, fetch_for_npc};
use trade_in::Trade;

pub(super) const CRYSTAL_D: u32 = 1458;
const STATION: u32 = 90001;
const LIMIT: i64 = 16;

#[derive(Clone, Copy, Debug)]
pub(super) struct Product {
    pub id: u32,
    pub npc: u32,
    pub at: Point,
    pub cost: i64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Material {
    pub offer: Offer,
    pub gross: i64,
    mass: f64,
}

impl Material {
    pub fn net(self, personal: bool) -> i64 {
        if personal {
            self.gross
        } else {
            crate::game_server::crystal_station::net(self.gross)
        }
    }
}

#[derive(Default)]
pub(super) struct Boutique {
    pub station: Option<Point>,
    pub products: Vec<Product>,
    pub inputs: Vec<Material>,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Order {
    pub target: u32,
    pub npc: u32,
    pub cost: i64,
    pub stage: Stage,
    #[serde(default)]
    pub forge: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trade: Option<Trade>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worn: Option<crate::persistence::bot_storage::trade_in::Worn>,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Stage {
    Buy {
        id: u32,
        vendor: u32,
        price: i64,
        count: i64,
    },
    Recycle {
        id: u32,
        count: i64,
        after: i64,
        personal: bool,
    },
    Appraise,
    Exchange,
    Blades,
    Forge,
}

impl Order {
    pub fn item(self) -> u32 {
        match self.stage {
            Stage::Buy { id, .. } | Stage::Recycle { id, .. } => id,
            Stage::Appraise | Stage::Exchange | Stage::Blades | Stage::Forge => self.target,
        }
    }
}

impl Boutique {
    pub fn build(
        world: &LoadedWorldData,
        locations: &HashMap<u32, Vec<Point>>,
        towns: &HashMap<&'static str, Town>,
        workshop: &production::Workshop,
    ) -> Self {
        let location = |id: u32| locations.get(&id)?.iter().min().copied();
        let mut result = Self {
            station: location(STATION),
            ..Default::default()
        };
        for npc in [GALLADUCCI_NPC_ID, ALEXANDRIA_NPC_ID] {
            let Some(at) = location(npc) else { continue };
            for row in fetch_for_npc(npc) {
                let id = row.result.self_id;
                if row.result.amount != 1
                    || !gear::validated(world, id)
                    || !world
                        .static_world
                        .get_item_meta(id)
                        .is_some_and(|m| m.rank.eq_ignore_ascii_case("c"))
                    || !world.item_wire.contains_key(&id)
                {
                    continue;
                }
                let mut charges = row.required.iter().filter(|r| r.self_id == CRYSTAL_D);
                if let Some(r) = charges.next()
                    && r.amount > 0
                    && charges.next().is_none()
                {
                    result.products.push(Product {
                        id,
                        npc,
                        at,
                        cost: r.amount,
                    });
                }
            }
        }
        // Compile the shop once. Local input, station and boutique can all be
        // reached on foot after paying the fare to Giran.
        if let Some(t) = towns.get("Giran") {
            for &q in &t.gear {
                if let Some(scrap) = workshop.scrap.get(&q.id)
                    && scrap.crystal == CRYSTAL_D
                    && scrap.yield_count > 1
                {
                    result.inputs.push(Material {
                        offer: q,
                        gross: scrap.yield_count,
                        mass: world.item_wire[&q.id].mass.max(0.),
                    });
                }
            }
        }
        result
    }

    pub fn funding(
        &self,
        b: &BotState,
        missing: i64,
        slots: i64,
        capacity: f64,
    ) -> Option<(Stage, i64, Point)> {
        let personal = production::can_recycle(b, CRYSTAL_D);
        if !personal && self.station.is_none() {
            return None;
        }
        self.inputs
            .iter()
            .filter_map(|input| {
                let net = input.net(personal);
                let count = (missing + net - 1) / net;
                let q = input.offer;
                if count > LIMIT.min(slots) || input.mass * count as f64 > capacity {
                    return None;
                }
                let total = q.price.checked_mul(count)?;
                Some((total, count, q))
            })
            .min_by_key(|(pay, n, q)| (*pay, *n, q.id))
            .map(|(pay, count, q)| {
                (
                    Stage::Buy {
                        id: q.id,
                        vendor: q.npc,
                        price: q.price,
                        count,
                    },
                    pay,
                    q.at,
                )
            })
    }

    pub fn product(&self, order: Order) -> Option<Product> {
        self.products
            .iter()
            .find(|p| (p.id, p.npc, p.cost) == (order.target, order.npc, order.cost))
            .copied()
    }

    pub fn material(&self, id: u32) -> Option<Material> {
        self.inputs.iter().copied().find(|r| r.offer.id == id)
    }
}

pub(super) struct Plan {
    pub order: Order,
    pub at: Point,
    pub route: routes::Route,
    pub spend: i64,
}

pub(super) fn plan(world: &LoadedWorldData, shops: &Suppliers, b: &BotState) -> Option<Plan> {
    if b.level < 40
        || b.kills == 0
        || b.kill_progress > 0.
        || b.observing_raid.is_some()
        || is_seated_bot(b)
        || l2_world_data::restart::closes_towns(b.karma)
    {
        return None;
    }
    let catalog = &shops.boutique;
    let held = b.spare(CRYSTAL_D);

    let funds = gear::budget(shops, b)?;
    let (slots, load, limit, max) = b.inventory_limits(world)?;
    let capacity = (max * 0.5).ceil() - 1. - load;
    let room = limit as i64 - slots;
    if capacity < 0. || room < 0 || funds < 0 {
        return None;
    }
    let fit = gear::Fitting::new(world, b)?;
    if let Some(forge) = shops.forges.plan(world, shops, b, &fit, funds) {
        return Some(forge);
    }

    let funds = gear::optional_funds(shops,b,funds);
    let mut best = None;
    let mut value = (0, 0., i64::MIN);
    let mut batch = Vec::new();
    for p in &catalog.products {
        let wire = &world.item_wire[&p.id];
        let priority = gear::priority(wire.slot as i32);
        if priority < value.0 {
            continue;
        }
        let Some(gain) = fit.gain(p.id) else { continue };
        if (priority, gain) < (value.0, value.1) {
            continue;
        }
        // Credit only a real replacement, and only when it reduces the
        // amount we must buy. Already funded orders keep the old item.
        let terms = (held < p.cost)
            .then(|| trade_in::quote(world, shops, b, &fit, p.id))
            .flatten();
        let credit = terms.as_ref().map_or(0, |q| q.net);
        let missing = p.cost - held - credit;
        let trade = terms.as_ref().map(|q| q.trade);
        if wire.mass > capacity + terms.as_ref().map_or(0., |q| q.mass)
            || (room == 0 && (trade.is_none() || missing > 0 || (missing < 0 && held == 0)))
        {
            continue;
        }
        let (stage, pay, at) = if missing <= 0 {
            if trade.is_some_and(|t| !t.personal) {
                (Stage::Appraise, 0, catalog.station?)
            } else {
                (Stage::Exchange, 0, p.at)
            }
        } else {
            let path = match batch.iter().find(|(cost, _)| *cost == missing) {
                Some(&(_, v)) => v,
                None => {
                    let v = catalog.funding(b, missing, room, capacity);
                    batch.push((missing, v));
                    v
                }
            };
            let Some(path) = path else { continue };
            path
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
        let spend = pay.saturating_add(route.fee());
        if spend > funds || (priority, gain, -spend) <= value {
            continue;
        }
        value = (priority, gain, -spend);
        best = Some(Plan {
            order: Order {
                target: p.id,
                forge: false,
                trade,
                worn: None,
                npc: p.npc,
                cost: p.cost,
                stage,
            },
            at,
            route,
            spend,
        });
    }
    best
}
