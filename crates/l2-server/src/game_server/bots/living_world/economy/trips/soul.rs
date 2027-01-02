//! Travel to the magister before quest admission. Once the matching
//! crystal is ready, buy only missing gemstones and visit the local smith.
use super::super::soul::{self as quest, Goal};
use super::*;
use crate::persistence::bot_storage::soul::broken;
use l2_items_core::soul_crystals::MAGISTERS;

#[derive(Default)]
pub(in crate::game_server::bots::living_world::economy) struct Services {
    magisters: Vec<(u32, Point)>,
    smiths: Vec<(u32, Point)>,
    pending: Vec<i64>,
}
impl Services {
    pub fn build(w: &LoadedWorldData, points: &HashMap<u32, Vec<Point>>) -> Self {
        let stations = |ids: &[u32]| {
            let mut v: Vec<_> = ids
                .iter()
                .flat_map(|&npc| {
                    points
                        .get(&npc)
                        .into_iter()
                        .flatten()
                        .map(move |&p| (npc, p))
                })
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        Self {
            magisters: stations(&MAGISTERS),
            smiths: stations(&w.souls.blacksmiths),
            pending: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Visit {
    object: i64,
    pub product: u32,
    npc: u32,
    stage: Stage,
}
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
enum Stage {
    Begin,
    Gems { item: u32, price: i64, count: i64 },
    Install { crystal: i64, enchant: i16 },
}
impl Visit {
    pub fn purpose(self) -> &'static str {
        match self.stage {
            Stage::Begin => "Soul crystal quest",
            Stage::Gems { .. } => "Gemstones",
            Stage::Install { .. } => "Weapon ability",
        }
    }
}
fn eligible(b: &BotState) -> bool {
    b.level >= 40
        && !b.dead
        && b.hp > 0.
        && !b.on_ambition()
        && !b.clan_duty()
        && b.observing_raid.is_none()
        && !is_seated_bot(b)
        && !b.extra_stats.contains_key("craftStationId")
        && !l2_world_data::restart::closes_towns(b.karma)
}
fn counter(b: &BotState, points: &[(u32, Point)]) -> Option<(u32, Point)> {
    points
        .iter()
        .copied()
        .min_by_key(|&(_, at)| distance(b, at) as i64)
}
fn ready(w: &LoadedWorldData, b: &BotState, g: Goal<'_>) -> Option<i64> {
    let d = quest::single(w, b)??;
    (d.id == g.recipe.crystal && g.matches(b) && quest::active(b)).then_some(d.object)
}
fn smith(
    w: &LoadedWorldData,
    shops: &Suppliers,
    b: &BotState,
    g: Goal<'_>,
) -> Option<(u32, Point, Stage)> {
    let crystal = ready(w, b, g)?;
    let (npc, at) = counter(b, &shops.soul_services.smiths)?;
    let enchant = b
        .profile
        .as_ref()?
        .kit
        .items
        .iter()
        .find(|r| r.id == g.object)?
        .enchant;
    Some((npc, at, Stage::Install { crystal, enchant }))
}
fn route(
    w: &LoadedWorldData,
    shops: &mut Suppliers,
    b: &BotState,
    now: i64,
) -> Option<(Visit, Point, Route)> {
    if !eligible(b) || b.kill_progress > 0. || !b.bag.souls.is_empty() {
        return None;
    }
    let held = quest::single(w, b)?;
    let g = shops.soul_reviews.choose(w, b, held, now)?;
    let r = g.recipe;
    let mut spend = 0;
    let (npc, at, stage) = if ready(w, b, g).is_some() {
        let count = r.units.saturating_sub(b.spare(r.gem));
        if count > 0 {
            let offer = shops.orders.npc(r.gem)?;
            spend = offer.price.checked_mul(count)?;
            if quantity(w, b, r.gem, offer.price, count) != count {
                return None;
            }
            (
                offer.npc,
                offer.at,
                Stage::Gems {
                    item: r.gem,
                    price: offer.price,
                    count,
                },
            )
        } else {
            smith(w, shops, b, g)?
        }
    } else {
        if let Some(d) = held.filter(|d| !broken(d.id)) {
            if quest::active(b) && g.matches(b) || !w.souls.crystals.get(&d.id)?.fits(g.target) {
                return None;
            }
        }
        let starter = g.target.color.starter();
        if held.is_none() && !b.can_receive(w, starter, 1, w.item_wire.get(&starter)?.stackable) {
            return None;
        }
        let (npc, at) = counter(b, &shops.soul_services.magisters)?;
        (npc, at, Stage::Begin)
    };
    let route = Route::town(b, here(b), at, b.spare(SCROLL) > 0)?;
    if route.fee().checked_add(spend)? > wishes::spare(shops, b)? {
        return None;
    }
    Some((
        Visit {
            object: g.object,
            product: r.product,
            npc,
            stage,
        },
        at,
        route,
    ))
}
pub(super) fn visit(
    w: &LoadedWorldData,
    shops: &mut Suppliers,
    b: &mut BotState,
    work: &mut BotWork,
    now: i64,
) -> bool {
    let Some((crystal, at, route)) = route(w, shops, b, now) else {
        return false;
    };
    if !depart(b, at, Some(Seller::Soul { crystal }), route, now) {
        return false;
    }
    work.soul_visits += 1;
    true
}

/// Use eligible solo grounds only between encounters. A party, recovery
/// route or clan assignment owns the destination until it releases the bot.
pub(super) fn hunt(
    w: &LoadedWorldData,
    index: &HuntingSpots,
    spots: &[BotSpot],
    b: &mut BotState,
    now: i64,
) -> bool {
    if !quest::active(b)
        || b.party_id.is_some()
        || !eligible(b)
        || b.kill_progress > 0.
        || b.hunt.as_ref().is_some_and(|h| h.engaged())
        || b.extra_stats
            .get("clanPartyObjective")
            .is_some_and(|v| v["status"] == "open")
        || b.extra_stats
            .get("huntingRecovery")
            .is_some_and(|v| v["levelPenalty"].as_f64().unwrap_or(0.) > 0.)
        || b.extra_stats
            .get("equipmentPlan")
            .is_some_and(|v| v["status"] == "active" && v["next"]["spotId"].is_string())
    {
        return false;
    }
    let Some(g) = Goal::current(w, b) else {
        return false;
    };
    let stage = if let Some(d) = quest::single(w, b).flatten() {
        let Some(c) = w.souls.crystals.get(&d.id).filter(|c| c.advances(g.target)) else {
            return false;
        };
        c.stage
    } else if b.bag.amount(g.target.color.starter()) == 1
        && b.bag.souls.iter().any(|s| {
            matches!(
                s,
                crate::persistence::bot_storage::soul::Action::Begin { .. }
            )
        })
    {
        0
    } else {
        return false;
    };
    if w.souls
        .sources
        .get(&b.mob_id)
        .is_some_and(|s| !s.boss() && s.admits(stage))
    {
        return false;
    }
    let Some(spot) = index.soul_source(w, spots, b, stage) else {
        return false;
    };
    travel_to_field(b, spot, now);
    true
}

pub(super) fn arrive(w: &LoadedWorldData, l: &mut LivingWorld, idx: usize, v: Visit, now: i64) {
    let b = &mut l.bots[idx];
    let Some(trip) = b.errand.take() else {
        return;
    };
    let at = trip.goal;
    let g = Goal::named(w, b, v.object, v.product);
    if eligible(b)
        && near(b, at)
        && let Some(g) = g
    {
        match v.stage {
            Stage::Begin => {
                let retry = quest::single(w, b).flatten().is_some_and(|d| broken(d.id));
                if l.suppliers.soul_services.magisters.contains(&(v.npc, at))
                    && quest::begin(w, b, g).is_some()
                {
                    l.work.soul_quests += 1;
                    l.work.soul_replacements += u64::from(retry);
                    if hunt(w, &l.hunt_index, &l.spots, b, now) {
                        l.work.soul_routes += 1;
                    } else {
                        leave_shop(b, now);
                    }
                    let id = b.id;
                    l.link_snapshot(id);
                    return;
                }
            }
            Stage::Gems { item, price, count } => {
                if ready(w, b, g).is_some()
                    && g.recipe.gem == item
                    && count > 0
                    && g.recipe.units - b.spare(item) == count
                    && let Some(offer) = l.suppliers.orders.npc(item)
                    && (offer.at, offer.npc, offer.price) == (at, v.npc, price)
                    && price.checked_mul(count).is_some_and(|sum| {
                        wishes::spare(&l.suppliers, b).is_some_and(|budget| sum <= budget)
                    })
                    && quantity(w, b, item, price, count) == count
                    && purchase(w, b, &mut l.work, offer, count) == count
                {
                    l.work.soul_gems += count as u64;
                    let next = smith(w, &l.suppliers, b, g).is_some_and(|(npc, point, stage)| {
                        let Some(r) = Route::town(b, here(b), point, b.spare(SCROLL) > 0) else {
                            return false;
                        };
                        wishes::spare(&l.suppliers, b).is_some_and(|funds| funds >= r.fee())
                            && depart(
                                b,
                                point,
                                Some(Seller::Soul {
                                    crystal: Visit { npc, stage, ..v },
                                }),
                                r,
                                now,
                            )
                    });
                    if !next {
                        leave_shop(b, now);
                    }
                    let id = b.id;
                    l.link_snapshot(id);
                    return;
                }
            }
            Stage::Install { .. } => {
                // Castle state is owned by the world. Finish there, after
                // the regular checkpoint and outside this population loop.
                if l.suppliers.soul_services.smiths.contains(&(v.npc, at)) {
                    b.errand = Some(trip);
                    l.suppliers.soul_services.pending.push(b.id);
                    return;
                }
            }
        }
    }
    l.work.soul_misses += 1;
    leave_shop(b, now);
}

mod installation;
pub(in crate::game_server) use installation::finish_abilities;

#[cfg(test)]
mod tests;
