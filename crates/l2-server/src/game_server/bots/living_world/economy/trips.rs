use super::*;
use l2_bot_party_core::stay::{Bag as BagNeed, Bridge};
pub(super) mod blades;
mod boutique;
mod clan_orders;
mod guide;
mod orders;
pub(super) mod soul;
mod timing;
pub(in crate::game_server) use soul::finish_abilities;
mod hall;
pub(super) mod henna;
mod meeting;
use meeting::reserve;
mod quest;
mod restock;
mod siege;
pub(super) mod vault;
pub(in crate::game_server::bots::living_world) use quest::quest_supply;

fn start_bridge(b: &mut BotState, work: &mut BotWork, trip: gear::bridges::Trip, now: i64) -> Option<Bridge> {
    match trip {
        gear::bridges::Trip::Single(reason, q, route) => {
            let counter = Seller::Bridge { equipment: q.id, npc: q.npc, price: q.price };
            if !depart(b, q.at, Some(counter), route, now) { return None; }
            work.shopping_trips += 1;
            Some(reason)
        }
        gear::bridges::Trip::Pair(plan) => {
            if !boutique::start(b, plan, now) { return None; }
            work.dual_trips += 1;
            Some(Bridge::Weapon)
        }
    }
}

const REVIEW_MS: i64 = 90_000;
const WALK_GRACE_MS: i64 = 90_000;
pub(super) const REACH: f64 = 295.;
use super::routes::{Passage, Route, SCROLL};

/// Integer variant keeps saves from before workshops readable.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Seller {
    Npc(u32),
    Assignment { assignment: clan_orders::Ticket },
    Siege { ticket: siege::Ticket },
    Symbol {
        visit: henna::Visit,
    },
    Meet {
        meeting: meeting::Meeting,
        waiting: bool,
    },
    Restock {
        restock: reserve::Restock,
    },
    Luxury {
        order: luxury::Order,
    },
    Soul { crystal: soul::Visit },
    Mammon { unseal_return: Point },
    Commission {
        ticket: orders::Ticket,
    },
    Vault {
        keeper: u32,
    },
    Hall {
        hall: hall::Visit,
    },
    Guide {
        guide: u32,
    },
    Visit {
        plaza: bool,
    },
    ClanSupply {
        clan: i64,
        started: i64,
        npc: u32,
        id: u32,
        price: i64,
        target: i64,
    },
    Bridge { equipment: u32, npc: u32, price: i64 },
    Provision {
        npc: u32,
        id: u32,
        price: i64,
        target: i64,
    },
    Delivery {
        bid: demand::Bid,
    },
    Workshop(consignment::Order),
}

enum Arrival {
    Browse,
    Assignment(clan_orders::Ticket),
    Siege(siege::Ticket, Point),
    Symbol(henna::Visit),
    Meet(meeting::Meeting),
    Restock(reserve::Restock),
    Luxury(luxury::Order),
    Soul(soul::Visit),
    Mammon(Point),
    Commission(orders::Ticket),
    Hall(hall::Visit, i64),
    Guide(u32),
    Purchase(consignment::Order),
    Sale(demand::Bid),
}

impl Offer {
    pub(super) fn order(self) -> Option<consignment::Order> {
        Some(consignment::Order {
            owner: self.supplier?,
            id: self.id,
            price: self.price,
            target: None,
            units: Some(self.available),
            counter: self.counter,
        })
    }

    fn seller(self) -> Seller {
        self.order().map_or(Seller::Npc(self.npc), Seller::Workshop)
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(in crate::game_server::bots) struct Errand {
    from: Point,
    goal: Point,
    seller: Option<Seller>,
    /// Only the outgoing leg to the funded counter owns the current choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    planned: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    claims: Vec<super::orders::Claim>,
    start: i64,
    pub(in crate::game_server::bots::living_world) due: i64,
    scroll: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    via: Option<Passage>,
    #[serde(default)]
    hot: bool,
}

impl Errand {
    pub(super) fn holds_materials(&self) -> bool {
        matches!(
            self.seller,
            Some(
                Seller::Bridge { .. }
                | Seller::Meet { .. }
                    | Seller::Assignment { .. }
                    | Seller::Symbol { .. }
                    | Seller::Restock { .. }
                    | Seller::Luxury { .. }
                    | Seller::Commission { .. }
                    | Seller::Soul { .. }
                    | Seller::Mammon { .. }
            )
        )
    }

    pub(in crate::game_server::bots) fn purchase_item(&self) -> Option<u32> {
        match self.seller? {
            Seller::ClanSupply { id, .. } | Seller::Provision { id, .. } => Some(id),
            Seller::Bridge { equipment, .. } => Some(equipment),
            Seller::Siege { ticket } => Some(ticket.id),
            Seller::Luxury { order } => Some(order.item()),
            Seller::Commission { ticket } => Some(ticket.item()),
            Seller::Soul { crystal } => Some(crystal.product),
            Seller::Workshop(order) => Some(order.id),
            Seller::Symbol { visit } => Some(visit.dye),
            Seller::Meet { meeting, .. } => Some(meeting.id),
            Seller::Assignment { assignment } => Some(assignment.item()),
            Seller::Restock { restock } => Some(restock.id),
            _ => None,
        }
    }

    pub(in crate::game_server::bots) fn is_hall_visit(&self) -> bool {
        matches!(self.seller, Some(Seller::Hall { .. }))
    }

    pub(in crate::game_server::bots) fn purpose(&self) -> &'static str {
        match self.seller {
            None => "Hunting grounds",
            Some(Seller::Npc(_) | Seller::Provision { .. }) => "Restock",
            Some(Seller::Bridge { .. }) => "Equipment replacement",
            Some(Seller::Commission { ticket }) => ticket.purpose(),
            Some(Seller::Soul { crystal }) => crystal.purpose(),
            Some(Seller::Mammon { .. }) => "Blacksmith of Mammon",
            Some(Seller::Vault { .. }) => "Personal warehouse",
            Some(Seller::Hall { .. }) => "Clan hall",
            Some(Seller::Guide { .. }) => "Newbie guide",
            Some(Seller::Visit { plaza: true }) => "Town square",
            Some(Seller::Visit { plaza: false }) => "Town",
            Some(Seller::ClanSupply { .. }) => "Clan supplies",
            Some(Seller::Siege { .. }) => "Siege supplies",
            Some(Seller::Delivery { .. }) => "Delivery",
            Some(Seller::Luxury { order }) => match order.stage {
                luxury::Stage::Buy { .. } => "Crystal supplies",
                luxury::Stage::Appraise | luxury::Stage::Recycle { .. } => "Crystallization",
                luxury::Stage::Blades => "Buy swords",
                luxury::Stage::Forge => "Forge dual swords",
                luxury::Stage::Exchange => "Luxury shop",
            },
            Some(Seller::Workshop(_)) => "Workshop",
            Some(Seller::Symbol { visit }) => {
                if visit.price > 0 {
                    "Buy dyes"
                } else {
                    "Symbol Maker"
                }
            }
            Some(Seller::Meet { .. }) => "Trade meeting",
            Some(Seller::Assignment { assignment }) => assignment.purpose(),
            Some(Seller::Restock { .. }) => "Enchant scroll reserve",
        }
    }

    pub(in crate::game_server::bots::living_world) fn shift_for_pause(&mut self, shift: i64) {
        // Preserve the remaining duration of the paid leg. Global bids and
        // the real hall lease still expire independently during the pause.
        self.start = self.start.saturating_add(shift);
        self.due = self.due.saturating_add(shift);
        self.hot = false;
    }

    pub(in crate::game_server::bots::living_world) fn final_field_walk(&self, goal: Point) -> bool {
        self.seller.is_none() && self.via.is_none() && !self.scroll && self.goal == goal
    }

    pub(in crate::game_server::bots::living_world) fn plaza(&self) -> bool {
        matches!(self.seller, Some(Seller::Visit { plaza: true }))
    }

    fn target(&self, position: Point) -> Point {
        if self.scroll {
            position
        } else {
            self.via.map_or(self.goal, |r| r.gate)
        }
    }

    pub(super) fn bid(&self) -> Option<demand::Bid> {
        match self.seller {
            Some(Seller::Delivery { bid }) => Some(bid),
            _ => None,
        }
    }

    pub(super) fn order(&self) -> Option<consignment::Order> {
        match self.seller {
            Some(Seller::Workshop(order)) => Some(order),
            _ => None,
        }
    }
}

fn here(b: &BotState) -> Point {
    (b.loc_x, b.loc_y, b.loc_z)
}

fn aim(b: &mut BotState, goal: Point, now: i64) {
    b.move_from = here(b);
    b.move_started_ms = now;
    b.move_ends_ms = now;
    b.route.clear();
    (b.target_x, b.target_y, b.target_z) = goal;
    b.geo_snap_epoch = b.geo_snap_epoch.wrapping_add(1);
    reset_move_progress(b, now);
}

pub(in crate::game_server::bots::living_world) fn resume(
    bot: &mut BotState,
    now: i64,
    rewind: i64,
) {
    // Earlier saves may be partway along an impossible straight line out
    // of the underground map. Restart only that leg at its last real anchor.
    if let Some(t) = bot.errand.as_deref()
        && bot.activity == "traveling" && !bot.dead
        && t.via.is_none() && !t.scroll && t.seller.is_some()
        && routes::in_ruins(t.from) && !routes::in_ruins(t.goal)
        && let Some(route) = Route::town(bot, t.from, t.goal, false)
        && route.fee() == 0
        && let Some(t) = bot.errand.as_deref_mut()
    {
        (bot.loc_x, bot.loc_y, bot.loc_z) = t.from;
        t.via = route.via;
        t.start = now;
        t.due = now.saturating_add(route.duration);
        t.hot = false;
        bot.activity_started_ms = now;
        let target = t.target(t.from);
        aim(bot, target, now);
        return;
    }
    let Some(trip) = &mut bot.errand else { return };
    if bot.activity != "traveling" || bot.dead {
        bot.errand = None;
        return;
    }
    // An older restart could have saved a future departure and the zero
    // placeholder from trip_position_at. Restart *that leg* from its source,
    // preserving a prepaid scroll or the outstanding order.
    let shift = rewind.max(trip.start.saturating_sub(now));
    if let Some(Seller::Hall { hall }) = &mut trip.seller {
        hall.rewind(shift);
    }
    trip.start = trip.start.saturating_sub(shift);
    trip.due = trip.due.saturating_sub(shift);
    if (bot.loc_x, bot.loc_y, bot.loc_z) == (0, 0, 0) {
        (bot.loc_x, bot.loc_y, bot.loc_z) = trip.from;
    }
    bot.activity_started_ms = bot.activity_started_ms.min(now);
    let goal = trip.target((bot.loc_x, bot.loc_y, bot.loc_z));
    aim(bot, goal, now);
}

/// Debit only after checking both payment methods. On hot/cold handoff,
/// restart or entry into the next leg we only use the saved itinerary.
fn depart(b: &mut BotState, goal: Point, seller: Option<Seller>, route: Route, now: i64) -> bool {
    let mut debit = Bag::default();
    let paid_scroll = seller.is_some() && route.scroll();
    if b.adena < route.fee() || (paid_scroll && !debit.spend(b, SCROLL, 1)) {
        return false;
    }
    if paid_scroll {
        b.spend_bag(debit);
    }
    b.adena -= route.fee();
    let trip = Box::new(Errand {
        from: here(b),
        goal,
        seller,
        planned: None,
        claims: Vec::new(),
        start: now,
        due: now.saturating_add(route.duration),
        scroll: route.scroll(),
        via: route.via,
        hot: b.phase == "hot",
    });
    let target = trip.target(here(b));
    b.errand = Some(trip);
    "traveling".clone_into(&mut b.activity);
    b.activity_started_ms = now;
    aim(b, target, now);
    reset_bot_resolve_window(b, now);
    true
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn walk_to_first_field(
        &mut self,
        spot: &BotSpot,
        now: i64,
    ) {
        sync_bot_spot_location(self, spot, false);
        let goal = (spot.x, spot.y, spot.z);
        let route = Route::walk(self, here(self), goal);
        depart(self, goal, None, route, now);
    }
}

/// A change of field has only an outbound leg. The same clock, geodata
/// handoff and checkpoint rules apply to a walk back after shopping.
pub(in crate::game_server::bots::living_world) fn travel_to_field(
    b: &mut BotState,
    spot: &BotSpot,
    now: i64,
) {
    sync_bot_spot_location(b, spot, false);
    march(b, (spot.x, spot.y, spot.z), now);
}

pub(in crate::game_server::bots::living_world) fn march(b: &mut BotState, goal: Point, now: i64) {
    depart(b, goal, None, Route::field(b, here(b), goal), now);
}

/// At most one absent member per mission. The ticket is bound to this
/// mission and one specific NPC line. It grants no general shop visit.
pub(in crate::game_server::bots::living_world) fn clan_supply(
    world: &LoadedWorldData,
    shops: &Suppliers,
    b: &mut BotState,
    started: i64,
    now: i64,
) -> bool {
    if b.dead
        || !b.clan_duty()
        || b.errand.is_some()
        || b.phase != "cold"
        || b.activity != "hunting"
        || b.next_review_ms > now
        || b.kill_progress > 0.
        || b.hunt.as_ref().is_some_and(|h| h.engaged())
        || b.karma > 0
    {
        return false;
    }
    let Some(needs) = Need::current(b) else {
        return false;
    };
    for need in needs.into_iter().filter(|n| n.minimum > 0 && n.missing > 0) {
        let Some(q) = shops.nearest(b, need.id) else {
            continue;
        };
        let count = quantity(world, b, q.id, q.price, need.missing);
        if count <= 0 {
            continue;
        }
        let Some(route) = Route::town(b, here(b), q.at, b.spare(SCROLL) > 0) else {
            continue;
        };
        if q.price > b.adena.saturating_sub(route.fee()) {
            continue;
        }
        let seller = Seller::ClanSupply {
            clan: b.clan_id,
            started,
            npc: q.npc,
            id: q.id,
            price: q.price,
            target: b.spare(q.id).saturating_add(count),
        };
        if depart(b, q.at, Some(seller), route, now) {
            b.extra_stats
                .insert("nativeClanSupply".into(), json!(started));
            return true;
        }
    }
    false
}

pub(super) fn provision(b: &mut BotState, q: Offer, target: i64, now: i64) {
    let seller = match q.supplier {
        Some(owner) => Seller::Workshop(consignment::Order {
            owner,
            counter: None,
            id: q.id,
            price: q.price,
            target: Some(target),
            units: Some(target.saturating_sub(b.spare(q.id))),
        }),
        None => Seller::Provision {
            npc: q.npc,
            id: q.id,
            price: q.price,
            target,
        },
    };
    if !Route::town(b, here(b), q.at, b.spare(SCROLL) > 0)
        .is_some_and(|route| depart(b, q.at, Some(seller), route, now))
    {
        // The next readiness check sees the unfilled order and cancels the pull.
        "preparing".clone_into(&mut b.activity);
        b.activity_started_ms = now;
    }
}

pub(in crate::game_server::bots::living_world) fn visit_plaza(
    b: &mut BotState,
    at: Point,
    now: i64,
) -> bool {
    let Some(route) = Route::town(b, here(b), at, b.spare(SCROLL) > 0) else {
        return false;
    };
    depart(b, at, Some(Seller::Visit { plaza: true }), route, now)
}

fn leave_shop(b: &mut BotState, now: i64) {
    if b.on_ambition() {
        done(b, now);
    } else if b.observing_raid.is_some() {
        "preparing".clone_into(&mut b.activity);
        b.activity_started_ms = now;
        reset_bot_resolve_window(b, now);
        aim(b, here(b), now);
    } else {
        march(b, (b.spot_x, b.spot_y, b.spot_z), now);
    }
}

fn done(b: &mut BotState, now: i64) {
    b.errand = None;
    if b.courier.is_some() {
        b.enter_courier(now);
        return;
    }
    if b.on_ambition() {
        b.enter_ambition(now);
        return;
    }
    "hunting".clone_into(&mut b.activity);
    b.activity_started_ms = now;
    b.next_review_ms = now.saturating_add(REVIEW_MS);
    // Keep the cooldown on a refused sale. A completed order with
    // another goal can take the next step as soon as it gets home.
    if b.decisions.mind.woken & situations::BUILD != 0
        && !l2_world_data::restart::closes_towns(b.karma)
        && wishes::has_plan(b) && wishes::preferred_item(b).is_none()
    {
        b.prompt_review(now);
    }
    let goal = (b.spot_x, b.spot_y, b.spot_z);
    aim(b, goal, now);
    reset_bot_resolve_window(b, now);
}

pub(super) fn near(b: &BotState, point: Point) -> bool {
    distance(b, point) <= REACH && b.loc_z.abs_diff(point.2) <= 300
}

/// Only mode 2 carries coordinates. Never ingest the origin placeholder
/// returned before a run has started.
fn interpolate(b: &mut BotState, from: Point, to: Point, start: i64, due: i64, now: i64) {
    if now >= due {
        (b.loc_x, b.loc_y, b.loc_z) = to;
    } else if now >= start {
        let p = trip_position_at(
            true,
            start as f64,
            due as f64,
            due as f64,
            from.0 as f64,
            from.1 as f64,
            from.2 as f64,
            to.0 as f64,
            to.1 as f64,
            to.2 as f64,
            now as f64,
        );
        if p.mode == 2 {
            (b.loc_x, b.loc_y, b.loc_z) = (p.loc_x as i32, p.loc_y as i32, p.loc_z as i32);
        }
    }
}

fn arrive(b: &mut BotState, trip: &mut Errand, now: i64, work: &mut BotWork) -> bool {
    let hot = b.phase == "hot";
    if matches!(trip.seller, Some(Seller::Meet { waiting: true, .. })) {
        trip.hot = hot;
        return true;
    }
    if let Some(Seller::Hall { hall }) = trip.seller
        && hall.waiting()
    {
        trip.hot = hot;
        return hall.reached(b, trip.goal, now, trip.due);
    }
    if hot != trip.hot {
        // Visible actors own movement. Only the unfinished walk is replanned.
        trip.hot = hot;
        if !trip.scroll
            && !trip
                .via
                .is_some_and(|p| near(b, p.gate) && now >= trip.start.saturating_add(p.lead))
        {
            trip.from = here(b);
            trip.start = now;
            let duration = if let Some(p) = &mut trip.via {
                p.lead = routes::run(b, trip.from, p.gate);
                p.duration(b, trip.goal)
            } else {
                routes::run(b, trip.from, trip.goal).max(1000)
            };
            trip.due = now.saturating_add(duration);
            aim(b, trip.target(here(b)), now);
        }
    }
    while let Some(via) = trip.via {
        let gate_at = trip.start.saturating_add(via.lead);
        let land_at = gate_at.saturating_add(via.transit);
        if !trip.scroll {
            if !hot {
                interpolate(b, trip.from, via.gate, trip.start, gate_at, now);
            }
            if !near(b, via.gate) {
                return false;
            }
        }
        if now < land_at {
            return false;
        }
        if trip.seller.is_some() {
            work.paid_town_trips += 1;
            work.travel_scrolls += u64::from(trip.scroll);
            work.gatekeeper_fares = work.gatekeeper_fares.saturating_add(via.fee.max(0) as u64);
        } else {
            work.field_transfers += 1;
        }
        trip.from = via.landing;
        trip.via = via.onward(b);
        trip.scroll = false;
        trip.start = if hot { now } else { land_at };
        let remaining = trip.via.map_or_else(
            || routes::run(b, trip.from, trip.goal).max(1000),
            |p| p.duration(b, trip.goal),
        );
        trip.due = trip.start.saturating_add(remaining);
        (b.loc_x, b.loc_y, b.loc_z) = trip.from;
        aim(b, trip.target(trip.from), now);
    }
    if trip.scroll {
        // Legacy checkpoints only recorded a paid local recall.
        if now < trip.due {
            return false;
        }
        let t = regional_town(trip.goal.0 as f64, trip.goal.1 as f64, trip.goal.2 as f64).town;
        trip.from = (t.loc_x as i32, t.loc_y as i32, t.loc_z as i32);
        (b.loc_x, b.loc_y, b.loc_z) = trip.from;
        trip.start = now;
        trip.due = now.saturating_add(routes::run(b, trip.from, trip.goal).max(1000));
        trip.scroll = false;
        aim(b, trip.goal, now);
    }
    if now < trip.start {
        return false;
    }
    if !hot {
        interpolate(b, trip.from, trip.goal, trip.start, trip.due, now);
        return now >= trip.due;
    }
    if let Some(Seller::Hall { hall }) = trip.seller {
        return hall.reached(b, trip.goal, now, trip.due);
    }
    if matches!(trip.seller, Some(Seller::Mammon { .. })) {
        return distance(b, trip.goal) <= 200. && b.loc_z.abs_diff(trip.goal.2) <= 200;
    }
    near(b, trip.goal)
}

/// A paid receipt posts GoalDone itself. A stale order must not
/// invalidate a newer choice, nor authorize a second purchase.
fn finish_purchase(b: &mut BotState, planned: Option<u32>) {
    if planned.is_some() && wishes::preferred_item(b) == planned {
        b.post(situations::Event::VisitFailed);
    }
}


/// The previous stop has a receipt. A new leg goes through the same path,
/// scroll debit, reservation and seller rules as the original one.
fn continue_purchase(
    world: &LoadedWorldData,
    shops: &mut Suppliers,
    b: &mut BotState,
    work: &mut BotWork,
    planned: Option<u32>,
    now: i64,
) -> bool {
    let Some(done) = planned else {
        return false;
    };
    let Some((offer, route)) = wishes::next(world, shops, b, work, done, now) else {
        return false;
    };
    let seller = offer.seller();
    if !depart(b, offer.at, Some(seller), route, now) {
        b.post(situations::Event::VisitFailed);
        return false;
    }
    b.errand.as_mut().expect("bot has an active errand").planned = Some(offer.id);
    wishes::fare(b, offer, route.fee());
    if let Seller::Workshop(order) = seller {
        shops.workshops.claim(order);
        work.wish_store_trips += 1;
    } else {
        work.wish_npc_trips += 1;
    }
    work.shopping_trips += 1;
    shops.watch_purchase(b);
    true
}

fn advance(
    world: &LoadedWorldData,
    shops: &mut Suppliers,
    holds: &super::super::conflicts::Holds,
    b: &mut BotState,
    work: &mut BotWork,
    chatter:&mut crate::game_server::bots::chatter::Chatter,
    trace: &mut crate::game_server::bots::trace::Trace,
    now: i64,
) -> Option<Arrival> {
    let planned = b.errand.as_ref().and_then(|t| t.planned);
    let abort = |b: &mut BotState| {
        if planned.is_some() && wishes::preferred_item(b) == planned {
            b.post(situations::Event::GoalFailed);
        }
    };
    if b.dead || b.activity != "traveling" {
        abort(b);
        b.errand = None;
        return None;
    }
    // Karma closes town shops. A field leg on foot remains valid,
    // including a party member rejoining a shared hunting ground.
    if l2_world_data::restart::closes_towns(b.karma)
        && b.errand.as_ref().is_some_and(|t| t.seller.is_some() || t.via.is_some() || t.scroll)
    {
        abort(b);
        done(b, now);
        return None;
    }
    let mut trip = b.errand.take().expect("bot has an active errand");
    // Travel earns only moving regeneration. The hot actor owns its own
    // clock while visible. Rebase on every handoff and every leg.
    if b.phase == "cold"
        && !trip.hot
        && !matches!(trip.seller, Some(Seller::Hall { hall }) if hall.waiting())
        && let Some(p) = &b.profile
    {
        let secs = now.saturating_sub(b.last_resolved_ms).max(0) as f64 / 1000.;
        let regen = secs * l2_stat_core::regen_state_multiplier(false, !trip.scroll);
        b.hp = (b.hp + p.hp_regen * regen).min(b.max_hp);
        b.mp = (b.mp + p.mp_regen * regen).min(b.max_mp);
    }
    b.last_resolved_ms = now;
    if !arrive(b, &mut trip, now, work) {
        if b.phase == "hot" && now > trip.due.saturating_add(WALK_GRACE_MS) {
            // Failure to walk is neither arrival nor permission to buy remotely.
            abort(b);
            done(b, now);
        } else {
            b.errand = Some(trip);
        }
        return None;
    }
    let town = regional_town(b.loc_x as f64, b.loc_y as f64, b.loc_z as f64)
        .town
        .name;
    town.clone_into(&mut b.town);
    town.clone_into(&mut b.current_region);
    if trip.seller.is_some() {
        b.risk.forget("arrived_town");
        holds.heard(b, work);
    }
    let Some(seller) = trip.seller else {
        if b.observing_raid.is_some() {
            "raid".clone_into(&mut b.activity);
            b.activity_started_ms = now;
            aim(b, here(b), now);
            reset_bot_resolve_window(b, now);
            return None;
        }
        done(b, now);
        return None;
    };
    if matches!(seller, Seller::Npc(_) | Seller::Workshop(_) | Seller::Visit { .. }) {
        // The next leg may be a local delivery or a vault stop. Observe
        // the actual counter before that leg can replace the itinerary.
        let own = planned.is_some() && wishes::preferred_item(b) == planned;
        let event = if own { situations::Event::OwnTown } else { situations::Event::Town };
        b.hear_stop(trace, situations::Place::Visit, now);
        b.raise_at(trace, event, situations::Place::Open, 0, now);
    }
    if let Seller::Bridge { equipment, npc, price } = seller {
        if near(b, trip.goal)
            && let Some((q, sales)) = gear::bridges::resolve(world, shops, b, trip.goal, npc, equipment, price)
        {
            surplus::weapon::sell(b, work, &sales);
            if purchase(world, b, work, q, 1) > 0 && b.phase == "hot" {
                chatter.local(b.id, crate::game_server::bots::chatter::Event::Bought(q.id, npc));
            }
        }
        leave_shop(b, now);
        return None;
    }
    if let Seller::Siege { ticket } = seller {
        return Some(Arrival::Siege(ticket, trip.goal));
    }
    if let Seller::Hall { hall } = seller {
        return Some(Arrival::Hall(hall, now.saturating_sub(trip.start)));
    }
    b.buffs.declined = false;
    if let Seller::Guide { guide } = seller {
        b.buffs.declined = true;
        return Some(Arrival::Guide(guide));
    }
    if let Seller::Mammon { unseal_return } = seller {
        return Some(Arrival::Mammon(unseal_return));
    }
    if let Seller::Vault { keeper } = seller {
        return vault::arrive(world, shops, b, keeper, trip.goal, work, now)
            .then_some(Arrival::Browse);
    }
    if let Seller::Assignment { assignment } = seller {
        b.errand = Some(trip);
        return Some(Arrival::Assignment(assignment));
    }
    if let Seller::Meet { meeting, .. } = seller {
        b.errand = Some(trip);
        return Some(Arrival::Meet(meeting));
    }
    if let Seller::Restock { restock } = seller {
        return Some(Arrival::Restock(restock));
    }
    if let Seller::Symbol { visit } = seller {
        b.errand = Some(trip);
        return Some(Arrival::Symbol(visit));
    }
    if let Seller::Soul { crystal } = seller {
        b.errand=Some(trip);
        return Some(Arrival::Soul(crystal));
    }
    if let Seller::Commission { ticket } = seller {
        b.errand = Some(trip);
        return Some(Arrival::Commission(ticket));
    }
    if let Seller::Luxury { order } = seller {
        b.errand = Some(trip);
        return Some(Arrival::Luxury(order));
    }
    if let Seller::Delivery { bid } = seller {
        b.errand = Some(trip);
        return Some(Arrival::Sale(bid));
    }
    if let Seller::ClanSupply {
        clan,
        started,
        npc,
        id,
        price,
        target,
    } = seller
    {
        let ticket = b
            .extra_stats
            .remove("nativeClanSupply")
            .and_then(|v| v.as_i64());
        if b.clan_id == clan
            && b.clan_duty()
            && ticket == Some(started)
            && let Some(need) =
                Need::current(b).and_then(|lines| lines.into_iter().find(|n| n.id == id))
            && let Some(q) = shops.quote(b, id)
            && q.npc == npc
            && q.at == trip.goal
            && q.price == price
        {
            purchase(
                world,
                b,
                work,
                q,
                need.missing.min(target.saturating_sub(b.spare(id))),
            );
        }
        leave_shop(b, now);
        return None;
    }
    let before = (
        work.npc_sales,
        work.npc_purchases,
        work.storage_fees,
        work.retrieved_shots,
    );
    storage::hunter_visit(world, b, work);
    let seller = match seller {
        Seller::Visit { .. } => {
            if town == "Giran" {
                "shopping".clone_into(&mut b.activity);
                b.activity_started_ms = now;
                b.next_ambient_move_ms = now;
                aim(b, here(b), now);
                reset_bot_resolve_window(b, now);
            } else {
                march(b, (b.spot_x, b.spot_y, b.spot_z), now);
            }
            return None;
        }
        Seller::Workshop(order) => return Some(Arrival::Purchase(order)),
        Seller::Delivery { .. }
        | Seller::Guide { .. }
        | Seller::Vault { .. }
        | Seller::Mammon { .. }
        | Seller::Luxury { .. }
        | Seller::Hall { .. }
        | Seller::Symbol { .. }
        | Seller::Soul { .. }
        | Seller::Meet { .. }
        | Seller::Assignment { .. }
        | Seller::Restock { .. }
        | Seller::Commission { .. }
        | Seller::Bridge { .. }
        | Seller::Siege { .. }
        | Seller::ClanSupply { .. } => unreachable!(),
        Seller::Provision {
            npc,
            id,
            price,
            target,
        } => {
            if (b.observing_raid.is_some() || b.on_ambition())
                && let Some(q) = shops.quote(b, id)
                && q.npc == npc
                && q.at == trip.goal
                && q.price == price
            {
                purchase(world, b, work, q, target.saturating_sub(b.spare(id)));
            }
            leave_shop(b, now);
            return None;
        }
        Seller::Npc(npc) => npc,
    };
    if let Some(t) = shops.towns.get(town) {
        // Protect a local buyer's better quote before clearing the bag
        // at NPC rates. The item stays with its seller until arrival.
        let local = shops.bids.delivery(world, b, &shops.production, true);
        shops
            .clearance
            .sell_except(world, b, work, local.map(|(bid, _, _)| bid.id));
        if let Some(offer) = wishes::at_counter(world, shops, b, seller, trip.goal) {
            if purchase(world, b, work, offer, 1)>0 && b.phase=="hot" {
                chatter.local(b.id,crate::game_server::bots::chatter::Event::Bought(offer.id, seller));
            }
        }
        if let Some(needs) = Need::current(b) {
            // Small safety stock first, then fill to the full target. The
            // wallet and free load are read again for each accepted line.
            for minimum in [true, false] {
                for need in needs {
                    let Some(&q) = t.supplies.get(&need.id) else {
                        continue;
                    };
                    if q.npc != seller || q.at != trip.goal || !b.shot_budget.funds(q.id, q.price) {
                        continue;
                    }
                    let want = if minimum {
                        need.minimum
                    } else {
                        need.missing - need.minimum
                    };
                    let want = kit::allowed(b, q.id, q.price, want);
                    if purchase(world, b, work, q, want)==0 && minimum && want>0
                       && need.id==needs[1].id && q.price>b.adena && b.phase=="hot" {
                        chatter.local(b.id,crate::game_server::bots::chatter::Event::TooExpensive(q.id));
                    }
                }
            }
        }
        finish_purchase(b, planned);
        shops.remember_sale(b);
        if continue_purchase(world, shops, b, work, planned, now) {
            work.npc_visits += 1;
            return None;
        }
        if !b.material_team() && let Some((bid, at, route)) = local
            && depart(b, at, Some(Seller::Delivery { bid }), route, now)
        {
            shops.bids.claim(world, &shops.production, bid);
            work.npc_visits += 1;
            work.bid_trips += 1;
            return None;
        }
        if !b.material_team() && let Some(offers) = shops.towns.get(town).and_then(|t| t.ores.get(&(seller, trip.goal)))
            && let Some(bid) = shops.bids.pickup(world, b, work, offers, &shops.production)
        {
            let route = Route {
                via: None,
                duration: routes::run(b, here(b), bid.at).max(500),
            };
            if depart(b, bid.at, Some(Seller::Delivery { bid }), route, now) {
                work.npc_visits += 1;
                work.bid_trips += 1;
                return None;
            }
        }
    } else {
        finish_purchase(b, planned);
    }
    work.npc_visits += 1;
    if before
        == (
            work.npc_sales,
            work.npc_purchases,
            work.storage_fees,
            work.retrieved_shots,
        )
    {
        work.empty_npc_visits += 1;
    }
    if vault::start(world, shops, b, work, now) {
        return None;
    }
    // When unloading a full bag, use the newly freed slots before paying
    // for another town trip. Survival supplies and local bids come first.
    if work.npc_sales > before.0
        && !b.clan_duty()
        && !b.on_ambition()
        && boutique::visit(world, shops, b, work, now)
    {
        return None;
    }
    Some(Arrival::Browse)
}

#[cfg(test)]
fn destination(world: &LoadedWorldData, shops: &Suppliers, b: &BotState) -> Option<Offer> {
    destination_with(world, shops, b, |stock| stock.or_else(||gear::upgrade(world, shops, b, None)))
}

fn destination_with(
    world: &LoadedWorldData, shops: &Suppliers, b: &BotState,
    gear: impl FnOnce(Option<Offer>) -> Option<Offer>,
) -> Option<Offer> {
    if b.dead
        || b.activity != "hunting"
        || b.observing_raid.is_some()
        || is_seated_bot(b)
        || l2_world_data::restart::closes_towns(b.karma)
    {
        return None;
    }
    let needs = Need::current(b)?;
    let arrows = needs[0];
    if arrows.minimum > 0
        && arrows.id > 0
        && b.spare(arrows.id) == 0
        && let Some(q) = shops.nearest(b, arrows.id)
        // The NPC clears surplus before selling supplies. A full bag
        // should travel to the arrow vendor, not a random potion shop.
        && (quantity(world, b, q.id, q.price, arrows.missing) > 0
            || b.inventory_limits(world).is_some_and(|(slots, load, limit, max)| {
                shops.sale_need(b, slots, load, limit, max).1
            }))
    {
        return Some(q);
    }
    // Do not break up a live fight. Revisit the bag between encounters.
    let (slots, load, limit, max_load) = b.inventory_limits(world)?;
    if shops.sale_need(b, slots, load, limit, max_load).1 {
        return shops.nearest(b, 1060);
    }
    // During a material contract, the bag and an empty bow can wake
    // a supply trip. Optional shopping must not strand the other owners.
    if b.material_team() || b.kills == 0 || b.adena <= 0 || b.kill_progress > 0. {
        return None;
    }
    let mut stock=None;
    // PartyStay: take shots and potions on a visit, never interrupt
    // the group just to top them up. An empty quiver was checked above.
    for n in needs.iter().take(3).filter(|n| n.minimum > 0 && !b.ordinary_party()) {
        if let Some(mut q) = shops
            .quote(b, n.id)
            .into_iter()
            .chain(shops.workshops.find(b, n.id, n.minimum))
            .filter(|q| b.shot_budget.funds(q.id, q.price))
            .min_by_key(|q| (q.price, distance(b, q.at) as i64))
        {
            q.available = q
                .available
                .min(quantity(world, b, q.id, q.price, n.missing));
            if q.available >= n.minimum {
                if n.id == arrows.id || kit::read(b).is_none() { return Some(q); }
                stock=Some(q);
                break;
            }
        }
    }
    gear(stock).or_else(|| {
        let (id, missing, budget) = shops.scrolls.buy(world, b, 0)?;
        let mut q = shops.workshops.find(b, id, 1)?;
        if q.counter.is_none() || q.price > budget {
            return None;
        }
        let fee = Route::town(b, here(b), q.at, b.spare(SCROLL) > 0)?.fee();
        q.available = quantity(
            world,
            b,
            id,
            q.price,
            missing
                .min(q.available)
                .min(budget.saturating_sub(fee) / q.price),
        );
        (q.available > 0).then_some(q)
    })
}

impl LivingWorld {
    // Bound stat projections per service pass, independently of the urgent
    // refill path. A deferred review leaves the existing reservation intact.
    fn review_purchase(&mut self, world: &LoadedWorldData, idx: usize, now: i64,
        room: &mut usize, can_depart: bool) -> Option<Option<Offer>> {
        let b = &self.bots[idx];
        let mut decision = None;
        let mut deferred = false;
        let mut failed = false;
        let mut held = false;
        let choice = destination_with(world, &self.suppliers, b, |stock| {
            if !can_depart {
                // Do not price the whole paperdoll for a trip that cannot
                // start. Empty quivers and a full bag were tested first.
                // Keep a pending refill here so field travel cannot replace it.
                if stock.is_some() {return stock;}
                deferred = true;
                return None;
            }
            if stock.is_none() && let Some(step) = wishes::held(world, &self.suppliers, b, now) {
                held = true;
                return step;
            }
            if b.level >= 5 && let Some(v) = improvement::valuation(
                self, world, b, self.suppliers.progression_cap,
            ) {
                if *room == 0 {
                    deferred = true;
                    return None;
                }
                *room -= 1;
                match wishes::choose(world, &self.suppliers, b, v) {
                    Ok(Some(plan)) => {
                        let offer = plan.offer;
                        decision = Some(plan);
                        return offer;
                    }
                    Ok(None) => {}
                    Err(_) => failed = true,
                }
            }
            stock.or_else(||gear::upgrade(world, &self.suppliers, b, None))
        });
        self.work.wish_held += u64::from(held);
        self.work.wish_errors += u64::from(failed);
        let b = &mut self.bots[idx];
        if deferred {
            let delay = if can_depart {
                self.work.wish_deferred += 1;
                500 + hash64(b.id as u64) % 3500
            } else {
                self.work.wish_busy += 1;
                15_000 + hash64(b.id as u64 ^ now as u64) % 30_000
            };
            b.next_review_ms = now.saturating_add(delay as i64);
            return None;
        }
        if let Some(plan) = decision {
            let side_purchase = plan.offer.is_none();
            b.decided(&mut self.trace, situations::BUILD, "purchase", |b| {
                let mut row = json!({"answer":plan.offer.map_or_else(||"save".into(),|q|q.id.to_string())});
                if let Some(id) = wishes::preferred_item(b) { row["was"]=Value::from(id.to_string()); }
                row
            });
            plan.publish(b, &mut self.work, now);
            self.suppliers.watch_purchase(b);
            self.trace.record(b.id, "detail", || {
                let p = &b.extra_stats["nativePurchase"];
                json!({"phase":"funding","wallet":b.adena,"item":p["item"],"unitPrice":p["price"],
                    "reserve":b.extra_stats["money"][2],"moneyPrice":b.extra_stats["money"][1],"missing":p["gap"]})
            });
            if side_purchase && let Some(mut q) = choice {
                // The scroll venue was looked up before the new money
                // packet existed. Only buy with the new free balance.
                let funds = self.suppliers.order_budget(b).unwrap_or(0);
                let fee = Route::town(b, here(b), q.at, b.spare(SCROLL) > 0)
                    .map_or(0, |r| r.fee());
                q.available = q.available.min(funds.saturating_sub(fee) / q.price.max(1));
                return Some((q.available > 0).then_some(q));
            }
        }
        Some(choice)
    }

    // A stalled final walk used to turn into a hunt thousands of units
    // away from its field. Recover only solo hunters, never paid errands,
    // fights, party objectives or a legitimate short delay at the field.
    pub(in crate::game_server::bots::living_world) fn recover_field_walk(
        &mut self, idx: usize, now: i64, activating: bool,
    ) -> bool {
        let b = &self.bots[idx];
        let goal = (b.spot_x, b.spot_y, b.spot_z);
        if b.phase != "hot" || b.dead || b.mob_id == 0 || b.party_id.is_some()
            || b.clan_duty() || b.material_team() || b.on_ambition() || b.direct_hunt()
            || b.observing_raid.is_some() || b.hunt.is_some() || b.kill_progress > 0.
            || l2_world_data::restart::closes_towns(b.karma)
            || self.bot_visibility.is_pve_active(b.id)
            || distance(b, goal) <= crate::game_server::bots::hot_bot_combat::field::RADIUS
        {
            return false;
        }
        let town = regional_town(b.loc_x.into(), b.loc_y.into(), b.loc_z.into()).town;
        let submerged = self.land_steps.as_ref().is_some_and(|f| {
            let z = self.tick_geo_world.as_ref()
                .and_then(|geo| geo.floor_z(b.loc_x, b.loc_y, b.loc_z)).unwrap_or(b.loc_z);
            !f(b.loc_x, b.loc_y, z.into(), z.into())
        });
        let stale_hunt = activating && b.activity == "hunting" && b.errand.is_none()
            && (submerged || b.current_region != town.name);
        let failed_walk = b.activity == "traveling" && b.errand.as_ref().is_some_and(|t| {
            t.final_field_walk(goal) && (submerged || (t.hot && (
                now > t.due.saturating_add(WALK_GRACE_MS)
                || self.geo_failed_until.get(&b.id).is_some_and(|&(failed, until)| {
                    failed == goal && until >= t.start && now >= until
                })
            )))
        });
        if !stale_hunt && !failed_walk {
            return false;
        }
        let own = self.held_from(b);
        let eligible = |s: &&BotSpot| {
            s.key != b.spot_id && s.habitat.ground.allows(b)
                && b.risk.permits(&self.hunt_index, &self.spots, b.level, s)
                && !self.contests.holds.repels(b, s, own)
                && self.land_steps.as_ref().is_none_or(|f| f(s.x, s.y, s.z.into(), s.z.into()))
        };
        let level = b.risk.target(b.level);
        let home = region_town_for_race(b.race);
        let from = here(b);
        let transfer = (b.level < 20 && home == b.current_region && home != town.name)
            .then(|| self.hunt_index.local_fields(&self.spots, home, level)
                .filter(eligible)
                .min_by_key(|s| hash64(b.id as u64 ^ s.habitat.field as u64))
                .and_then(|s| {
                    let route = Route::field(b, from, (s.x, s.y, s.z));
                    route.scroll().then_some((s, route))
                }))
            .flatten();
        let Some((dest, route)) = transfer.or_else(|| {
            let landing = (town.loc_x as i32, town.loc_y as i32, town.loc_z as i32);
            let s = self.hunt_index.choices(level).iter().map(|&i| &self.spots[i])
                .filter(eligible)
                .filter(|s| spot_town(s) == town.name)
                .min_by_key(|s| s.x.abs_diff(landing.0).saturating_add(s.y.abs_diff(landing.1)))?;
            Some((s, Route::recall_field(b, landing, (s.x, s.y, s.z))))
        }) else { return false };
        let b = &mut self.bots[idx];
        sync_bot_spot_location(b, dest, false);
        self.geo_failed_until.remove(&b.id);
        self.work.ground_unreachable += 1;
        depart(b, (dest.x, dest.y, dest.z), None, route, now)
    }

    #[cfg(test)]
    pub(in crate::game_server::bots::living_world) fn service_hunters(
        &mut self,
        world: &LoadedWorldData,
        now: i64,
    ) {
        self.visit_suppliers(world, None, now);
    }

    pub(in crate::game_server::bots::living_world) fn visit_suppliers(
        &mut self,
        world: &LoadedWorldData,
        store: Option<&Mutex<WorldStore>>,
        now: i64,
    ) {
        if now < self.suppliers.next_ms {
            return;
        }
        self.suppliers.next_ms = now.saturating_add(500);
        let started = std::time::Instant::now();
        let mut metrics = timing::Pass::default();
        let claims = metrics.reserve.begin();
        let mut reviews = 0usize;
        // Bound extra departures per pass, not by the length of other
        // hunters' trips. The rotating cursor shares these slots fairly.
        let mut weapon_room = 4usize;
        let mut wish_room = 12usize;
        let mut earning_room = 4usize;
        let mut material_room = 8usize;
        let mut direct_room = 3usize;
        let mut kit_room = 16usize;
        let mut repriced = 0usize;
        // One missing potion on an imported world must not empty every
        // hunting zone. Give urgent trips (empty bow, overweight) priority.
        self.suppliers.materials.holds.clear();
        self.suppliers.orders.crystals.holds.clear();
        let mut room = self
            .bots
            .len()
            .div_ceil(10)
            .saturating_sub(self.bots.iter().filter(|b| {
                b.errand.as_ref().is_some_and(|e| {
                    if !e.claims.is_empty() && matches!(e.seller, Some(Seller::Commission { .. })) {
                        self.suppliers.update_holds(&e.claims, true);
                    }
                    e.seller.is_some()
                })
            }).count());
        self.suppliers.materials.reconcile(&mut self.bots, &self.by_id);
        drop(claims);
        // Rotate the start of a saturated pass so high character IDs also
        // get a chance at the first available counter or travel slot.
        let n = self.bots.len();
        let start = self.suppliers.trip_cursor.min(n.saturating_sub(1));
        self.suppliers.trip_cursor = (start + n.div_ceil(31)) % n.max(1);
        for idx in (start..n).chain(0..start) {
            self.bots[idx].flush_outcomes(&mut self.trace, now);
            self.bots[idx].check_stock(&mut self.trace, now);
            self.bots[idx].check_money(&mut self.trace, now);
            self.bots[idx].check_coverage(&mut self.trace, now);
            let b = &self.bots[idx];
            if let Some(trip) = b.errand.as_deref() {
                let _advancing = metrics.trip(trip);
                if self.changing_kit(b.id) || self.is_trading(b.id) {
                    continue;
                }
                if trip.seller.is_none() && trip.hot && b.phase == "hot"
                    && (now > trip.due.saturating_add(WALK_GRACE_MS)
                        || self.geo_failed_until.contains_key(&b.id))
                    && self.recover_field_walk(idx, now, false)
                {
                    continue;
                }
                let b = &mut self.bots[idx];
                let planned = b.errand.as_ref().and_then(|t| t.planned);
                if let Some(arrival) = advance(world, &mut self.suppliers, &self.contests.holds, b, &mut self.work, &mut self.chatter, &mut self.trace, now) {
                    match arrival {
                        Arrival::Siege(ticket, goal) => {
                            siege::arrive(self, world, store, idx, ticket, goal, now);
                            done(&mut self.bots[idx], now);
                            continue;
                        }
                        Arrival::Hall(visit, elapsed) => {
                            hall::arrive(world, self, idx, visit, elapsed, now);
                            continue;
                        }
                        Arrival::Browse if self.bots[idx].material_team() => {
                            leave_shop(&mut self.bots[idx], now);
                            continue;
                        }
                        Arrival::Browse => {
                            // This trip has already consumed a travel slot.
                            // Before buying the return leg, let the visitor
                            // spend it on one side purchase as in ColdMarketService.
                            self.work.market_browsers += 1;
                            self.suppliers.scrolls.review(world, &self.bots[idx]);
                            if room > 0 && meeting::start(self, world, idx, now) {
                                room -= 1;
                                continue;
                            }
                            if reserve::start(self, world, idx, now)
                                || henna::start(self, world, idx, now)
                            {
                                continue;
                            }
                        }
                        Arrival::Assignment(ticket) => {
                            if !clan_orders::arrive(self, world, store, idx, ticket, now) {
                                continue;
                            }
                        }
                        Arrival::Meet(deal) => {
                            meeting::arrive(world, self, idx, deal, now);
                            continue;
                        }
                        Arrival::Restock(restock) => {
                            self.work.scroll_reserve_visits += 1;
                            reserve::collect(self, world, idx, restock, now);
                        }
                        Arrival::Symbol(visit) => {
                            henna::arrive(self, world, store, idx, visit, now);
                            continue;
                        }
                        Arrival::Soul(crystal) => {
                            soul::arrive(world, self, idx, crystal, now);
                            continue;
                        }
                        Arrival::Commission(ticket) => {
                            orders::arrive(world, self, idx, ticket, now);
                            continue;
                        }
                        Arrival::Luxury(order) => {
                            boutique::arrive(world, self, idx, order, now);
                            continue;
                        }
                        Arrival::Mammon(back) => {
                            let b = &self.bots[idx];
                            if b.party_id.is_none() && b.buffs.can_move(now.max(0) as u64) {
                                unsealing::exchange(world, self, idx);
                            }
                            march(&mut self.bots[idx], back, now);
                            continue;
                        }
                        Arrival::Guide(id) => {
                            guide::arrive(world, self, idx, id, now);
                            continue;
                        }
                        Arrival::Sale(bid) => {
                            // A paid scroll may still be in the checkpoint queue.
                            // Keep the original trip and its reservation while waiting.
                            if self.wait_for_delivery(idx, bid, now) {
                                continue;
                            }
                            self.bots[idx].errand = None;
                            if let Err(reason) = self.supply_material(world, store, idx, bid, now) {
                                self.work.bid_misses += 1;
                                *self
                                    .work
                                    .bid_exit_reasons
                                    .entry(reason.to_owned())
                                    .or_default() += 1
                            }
                        }
                        Arrival::Purchase(order) if order.counter.is_some() => {
                            if !store.is_some_and(|db| {
                                self.trade_at_counter(world, db, idx, order, now).is_some()
                            }) {
                                self.work.counter_misses += 1;
                            }
                        }
                        Arrival::Purchase(order) => {
                            if self.buy_from_workshop(world, idx, order, now).is_none() {
                                self.work.workshop_misses += 1;
                            }
                        }
                    }
                    let b = &mut self.bots[idx];
                    if matches!(arrival, Arrival::Purchase(_)) {
                        finish_purchase(b, planned);
                        if continue_purchase(
                            world,
                            &mut self.suppliers,
                            b,
                            &mut self.work,
                            planned,
                            now,
                        ) {
                            continue;
                        }
                    }
                    if matches!(arrival, Arrival::Purchase(_))
                        && !b.material_team()
                        && !b.clan_duty()
                        && b.observing_raid.is_none()
                        && let Some((bid, at, route)) =
                            self.suppliers
                                .bids
                                .delivery(world, b, &self.suppliers.production, true)
                        && depart(b, at, Some(Seller::Delivery { bid }), route, now)
                    {
                        self.suppliers
                            .bids
                            .claim(world, &self.suppliers.production, bid);
                        self.work.bid_trips += 1;
                        continue;
                    }
                    leave_shop(b, now);
                }
                continue;
            }
            if b.order_wait_until_ms > now {
                continue;
            }
            // Most hunters have a valid price and no visit due. Avoid
            // probing reservations and their persisted clan state on every
            // pass. Keep the urgent guide, hall and counter paths separate
            // from the shopping cooldown.
            let reminder = room > 0 && b.recruit_review == Some(RecruitCheck::Counter);
            // After the last admission a due review cannot change any
            // state this pass. Keep first-time staggering, reminders and
            // the independent budget for pricing a new class or grade.
            if reviews >= 256 && b.next_review_ms != 0 && !reminder
                && (b.next_review_ms <= now || repriced >= 256)
            {
                continue;
            }
            let hunting = !b.dead && b.activity == "hunting";
            let review = hunting && b.next_review_ms <= now && !self.suppliers.towns.is_empty();
            let reprice = repriced < 256 && hunting
                && (b.next_review_ms == 0 || b.next_review_ms > now)
                && !b.shot_budget.current(b);
            let (guide, hall) = if room > 0 && reviews < 256 {
                (guide::destination(b, now), self.services.halls.destination(b, now))
            } else {
                (None, None)
            };
            if !(review || reminder || reprice || guide.is_some() || hall.is_some())
                || self.changing_kit(b.id) || self.is_trading(b.id)
                || self.services.booked(b.id) || b.clan_duty()
            {
                continue;
            }
            let _review = metrics.review.begin();
            let b = &mut self.bots[idx];
            if let Some((id, goal)) = guide
                && !self.bot_visibility.is_pve_active(b.id)
                && !self.bot_visibility.is_retaliating(b.id)
                && guide::start(b, id, goal, now)
            {
                b.chose_rebuff(&mut self.trace, Rebuff::Guide, now);
                self.work.guide_visits += 1;
                room -= 1;
                reviews += 1;
                continue;
            }
            if let Some(h) = hall
                && !b.material_team()
                && !self.bot_visibility.is_pve_active(b.id)
                && !self.bot_visibility.is_retaliating(b.id)
                && hall::start(b, h, now)
            {
                b.chose_rebuff(&mut self.trace, Rebuff::Hall, now);
                self.work.hall_visits += 1;
                room -= 1;
                reviews += 1;
                continue;
            }
            // Reprice a new class, level or grade independently of the
            // shopping cooldown, with a bounded first pass after restore.
            if reprice {
                self.suppliers.review_shots(world, b, &self.market_counters);
                repriced += 1;
            }
            // A busy supplier gets one reminder, then a place in the
            // rotating admission pass as soon as capacity actually opens.
            if reminder {
                b.recruit_review = Some(RecruitCheck::Queued);
                b.next_review_ms = b.next_review_ms.min(now);
            }
            if self.suppliers.towns.is_empty()
                || b.next_review_ms > now
                || b.dead
                || b.activity != "hunting"
            {
                continue;
            }
            if b.next_review_ms == 0 {
                let bow = b
                    .profile
                    .as_ref()
                    .is_some_and(|p| p.ammo.arrow != 0 && b.spare(p.ammo.arrow) == 0);
                let period = if bow { 5000 } else { 600_000 };
                b.next_review_ms = now.saturating_add((hash64(b.id as u64) % period) as i64);
                continue;
            }
            if reviews >= 256 || self.bot_visibility.is_pve_active(b.id) {
                continue;
            }
            if (b.ordinary_party() || b.recruit_review.is_some()) && (b.kill_progress > 0.
                || b.hunt.as_ref().is_some_and(|m| m.engaged())
                || self.bot_visibility.is_retaliating(b.id))
            {
                if b.recruit_review.is_some() && b.phase == "cold" && b.party_id.is_none() {
                    self.work.party_recruit_fighting += 1;
                    b.recruit_review = Some(RecruitCheck::AfterPull);
                    // Combat normally wakes the review. A fallback covers
                    // visibility changes, death and cancelled encounters.
                    b.next_review_ms = now.saturating_add(REVIEW_MS);
                } else {
                    b.next_review_ms = now.saturating_add(2000);
                }
                continue;
            }
            if weapon_room > 0 && b.phase == "cold"
                && (b.party_id.is_none() || b.ordinary_party())
                && !self.bot_visibility.is_tracked(b.id) && !self.bot_visibility.is_retaliating(b.id)
                && !b.material_request() && !grounds::earning::commanded(b) && !b.war_patrol()
                && let Some(trip) = gear::bridges::first_grade(world, &self.suppliers, b)
                && let Some(reason) = start_bridge(b, &mut self.work, trip, now)
            {
                b.recruit_review = None;
                self.departure_stay(idx, BagNeed::Free, Some(reason), now);
                weapon_room -= 1;
                reviews += 1;
                continue;
            }
            if b.recruit_review.is_some() && room == 0 && b.party_id.is_none()
                && !b.profile.as_ref().is_some_and(|p| p.ammo.arrow != 0 && b.spare(p.ammo.arrow) == 0)
                && !b.inventory_limits(world).is_some_and(|(slots,weight,limit,max)| {
                    slots >= limit as i64 || (max > 0. && weight >= max * 0.5)
                })
            {
                // Keep the outstanding request until a town visit can
                // actually start. Do not rescore a funded weapon in a loop.
                self.work.party_recruit_busy += 1;
                b.recruit_review = Some(RecruitCheck::Counter);
                b.next_review_ms = now.saturating_add(REVIEW_MS + (hash64(b.id as u64) % 10_000) as i64);
                continue;
            }
            b.next_review_ms =
                now.saturating_add(REVIEW_MS + (hash64(b.id as u64) % 10_000) as i64);
            reviews += 1;
            self.suppliers.review_shots(world, b, &self.market_counters);
            self.suppliers.scrolls.review(world, b);
            // Solo shopping keeps its own priority, unless recruitment
            // explicitly deferred this hunter to complete a funded bridge.
            let deferred_join = b.recruit_review.take().is_some();
            self.work.party_recruit_service += u64::from(deferred_join);
            if room > 0 && b.phase == "cold" && !b.empty_quiver()
                && (b.ordinary_party() || (deferred_join && b.party_id.is_none()
                    && !b.material_request() && !grounds::earning::commanded(b) && !b.war_patrol()))
                && !self.bot_visibility.is_tracked(b.id) && !self.services.booked(b.id)
                && let Some(trip) = gear::bridges::find(world, &self.suppliers, b)
            {
                let Some(reason) = start_bridge(b, &mut self.work, trip, now) else { continue };
                self.departure_stay(idx, BagNeed::Free, Some(reason), now);
                room -= 1;
                continue;
            }
            // Only look for sealed equipment on a bounded economy review.
            // Check the actual counter and the inventory again on arrival.
            if room > 0 && b.phase == "cold" && b.party_id.is_none()
                && !b.hunt.as_ref().is_some_and(|h| h.engaged())
                && !self.bot_visibility.is_retaliating(b.id)
                && let Some(at) = unsealing::destination(world, &self.suppliers, b)
                && let Some(route) = Route::town(b, here(b), at, b.spare(SCROLL) > 0)
                && depart(b, at, Some(Seller::Mammon { unseal_return: here(b) }), route, now)
            {
                self.work.unseal_trips += 1;
                room -= 1;
                continue;
            }
            if b.material_team() && (b.kill_progress > 0. || b.hunt.as_ref().is_some_and(|h| h.engaged())) {
                continue;
            }
            if kit_room>0 && b.kills>0 && !b.clan_duty() && b.observing_raid.is_none() {
                kit_room-=1;
                self.review_kit(world,idx,now);
            }
            let decision = {
                let _pricing = metrics.valuation.begin();
                self.review_purchase(world, idx, now, &mut wish_room, room > 0)
            };
            let Some(choice) = decision else {
                // The limit on concurrent town visits covers paid errands.
                // Field-to-field moves have a separate simulation budget.
                if room == 0 && !self.review_direct(world, idx, now, &mut direct_room) {
                    self.review_earning(world, idx, now, &mut earning_room);
                }
                continue;
            };
            let b = &mut self.bots[idx];
            let planned = choice.is_some_and(|q| wishes::selected(b, q));
            // Keep raw inputs in circulation when the bag fills. Empty
            // quivers still take priority over any warehouse errand.
            if (room > 0 || choice.is_none())
                && !b.profile.as_ref().is_some_and(|p| p.ammo.arrow != 0 && b.spare(p.ammo.arrow) == 0)
                && !self.bot_visibility.is_retaliating(b.id)
                && vault::start(world, &self.suppliers, b, &mut self.work, now)
            {
                self.work.wish_warehouse += u64::from(planned);
                self.departure_stay(idx, BagNeed::Cleanup, None, now);
                room = room.saturating_sub(1);
                continue;
            }
            // The vault, above, may also be needed for a full bag. Once
            // relieved, go straight back to the agreed hunting ground.
            if b.material_team() && choice.is_none() {
                continue;
            }
            if room > 0
                && choice.is_none_or(|q| world.item_wire.get(&q.id).is_some_and(|w| !w.stackable && w.slot > 0))
                && !self.bot_visibility.is_retaliating(b.id)
                && boutique::visit(world, &mut self.suppliers, b, &mut self.work, now)
            {
                self.work.wish_other_route += u64::from(planned);
                room -= 1;
                continue;
            }
            if room > 0 && choice.is_none() && !self.bot_visibility.is_retaliating(b.id)
                && soul::hunt(world, &self.hunt_index, &self.spots, b, now)
            {
                self.work.soul_routes += 1;
                room -= 1;
                continue;
            }
            if self.review_material(world, idx, now, choice.is_some(), &mut material_room) {
                continue;
            }
            let b = &mut self.bots[idx];
            // Never delay an urgent refill for an optional delivery.
            if room > 0
                && choice.is_none()
                && let Some((bid, goal, route)) =
                    self.suppliers
                        .bids
                        .delivery(world, b, &self.suppliers.production, false)
                && depart(b, goal, Some(Seller::Delivery { bid }), route, now)
            {
                self.suppliers
                    .bids
                    .claim(world, &self.suppliers.production, bid);
                self.work.bid_trips += 1;
                room -= 1;
                continue;
            }
            if let Some(q) = choice {
                let mandatory = b
                    .profile
                    .as_ref()
                    .is_some_and(|p| p.ammo.arrow == q.id && b.spare(q.id) == 0)
                    || b.inventory_limits(world)
                        .is_some_and(|(slots, load, limit, max)| {
                            slots >= limit as i64 || load >= max * 0.5
                        });
                if !mandatory && room == 0 {
                    continue;
                }
                let Some(route) = Route::town(b, here(b), q.at, b.spare(SCROLL) > 0) else {
                    continue;
                };
                let mut q = q;
                if q.supplier.is_some() {
                    q.available = q
                        .available
                        .min(b.adena.saturating_sub(route.fee()) / q.price.max(1));
                    if q.available <= 0 {
                        continue;
                    }
                }
                let mut debit = 0;
                if planned && route.fee() > 0 {
                    match wishes::trip_debit(&self.suppliers, b, route.fee()) {
                        Some(n) => debit = n,
                        None if !mandatory => {
                            self.work.wish_unfunded_trips += 1;
                            self.trace.record(b.id, "detail", || json!({"phase":"travel","reason":"fare",
                                "outcome":"refused","tripFees":route.fee(),"wallet":b.adena,"item":q.id}));
                            continue;
                        }
                        None => {} // An empty quiver or a full bag cannot wait.
                    }
                }
                let seller = q.seller();
                if depart(b, q.at, Some(seller), route, now) {
                    if !mandatory {
                        room -= 1;
                    }
                    if planned {
                        b.errand.as_mut().expect("bot has an active errand").planned = Some(q.id);
                        self.work.wish_npc_trips += u64::from(q.supplier.is_none());
                        self.work.wish_store_trips += u64::from(q.supplier.is_some());
                        self.work.wish_extra_fares += u64::from(debit < route.fee());
                        wishes::fare(b, q, debit);
                        self.trace.record(b.id, "detail", || json!({"phase":"travel","tripFees":route.fee(),
                            "reserveDelta":-debit,"wallet":b.adena,"item":q.id,"unitPrice":q.price}));
                    }
                    if let Seller::Workshop(order) = seller {
                        self.suppliers.workshops.claim(order);
                    }
                    self.work.shopping_trips += 1;
                    if q.id == 1060
                        && b.inventory_limits(world)
                            .is_some_and(|(slots, load, limit, max)| {
                                self.suppliers.sale_need(b, slots, load, limit, max).1
                            })
                    {
                        self.work.cleanup_trips += 1;
                        self.departure_stay(idx, BagNeed::Cleanup, None, now);
                    }
                }
            } else if self.review_direct(world, idx, now, &mut direct_room)
                || self.review_earning(world, idx, now, &mut earning_room) {
                continue;
            } else if room > 0 && henna::start(self, world, idx, now) {
                room -= 1;
            } else if room >= 2 && meeting::start(self, world, idx, now) {
                room -= 2;
            } else if room > 0 && reserve::start(self, world, idx, now) {
                room -= 1;
            }
        }
        metrics.record(&mut self.work, started);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::game_server::tests::TempDirGuard;
    use std::sync::OnceLock;

    mod ammo;
    mod kit_stock;
    mod gear_receipt;
    mod purchase;
    mod bridges;
    mod unseal;
    mod saturation;

    #[test]
    fn direct_invite_releases_a_personal_trip_before_regroup() {
        use crate::game_server::bots::bot_visibility::tests::{add_tracked_bot, empty_state};

        let (_dir, runtime) = crate::game_server::teleport::tests::setup_runtime();
        let mut state = empty_state(&runtime.world_data);
        add_tracked_bot(&mut state, &runtime.world_data, -71_318, 258_271, -3_104, None);
        let now = state.epoch_now_ms();
        let bot = &mut state.sim.living.bots[0];
        march(bot, (-70_000, 258_271, -3_104), now);
        assert!(bot.errand.is_some());
        let id = bot.id;
        let mut out = Vec::new();
        runtime.on_ask_for_team_up(&mut state, 1, "TestBot", 0, &mut out);
        assert!(state.sim.parties.group_for_char(id).is_some());
        assert!(state.sim.living.bots[0].errand.is_none());

        let leader = state.sessions[&1].actor.as_ref().unwrap().char_id;
        assert!(state.hot_world.set_position(leader as u32, 90_000., 147_900., -3_888.));
        runtime.on_html_link(&mut state, 1, "companion-control regroup", &mut out);
        let bot = &state.sim.living.bots[0];
        assert!(bot.loc_x.abs_diff(90_000) <= 60 && bot.loc_y.abs_diff(147_900) <= 60);
        let actor = state.hot_world.get_entity(id as u32).unwrap();
        assert_eq!((actor.x as i32, actor.y as i32), (bot.loc_x, bot.loc_y));
    }

    pub(in crate::game_server::bots::living_world::economy) fn data() -> &'static Arc<LoadedWorldData> {
        static DATA: OnceLock<Arc<LoadedWorldData>> = OnceLock::new();
        DATA.get_or_init(|| {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
            Arc::new(LoadedWorldData::load_from_dir(&dir).unwrap())
        })
    }

    pub(in crate::game_server::bots::living_world::economy) fn new_hunter() -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld, Offer) {
        let guard = TempDirGuard::new("supply-trip");
        let mut st = WorldStore::open(&guard.path.join("world.sqlite"))
            .unwrap()
            .0;
        st.set_world_data(std::sync::Arc::clone(data()));
        let store = Arc::new(Mutex::new(st));
        let mut bot = make_bot_with_class(
            data(),
            &[],
            &store,
            47,
            "human",
            47,
            Some(45),
            1000,
            78,
            Some(9),
            None,
            None,
        )
        .unwrap();
        assert_eq!((bot.adena, bot.sp), (45 * 85, 45 * 45 * 3));
        bot.activity = "hunting".into();
        bot.merchant_title = None;
        let ammo = bot.profile.as_ref().unwrap().ammo;
        assert_ne!(ammo.arrow, 0, "Hawkeye kit must include a bow");
        let mut living = LivingWorld::default();
        living.suppliers = Suppliers::build(data());
        let q = living
            .suppliers
            .nearest(&bot, ammo.arrow)
            .expect("merchant selling matching arrows");
        assert!(q.price > 0);
        bot.current_region = regional_town(q.at.0 as f64, q.at.1 as f64, q.at.2 as f64)
            .town
            .name
            .into();
        bot.loc_x = q.at.0 + 4000;
        bot.loc_y = q.at.1;
        bot.loc_z = q.at.2;
        (bot.spot_x, bot.spot_y, bot.spot_z) = here(&bot);
        bot.next_review_ms = 1;
        living.add_bot(bot);
        (guard, store, living, q)
    }

    fn guide_hunter() -> (TempDirGuard, Arc<Mutex<WorldStore>>, LivingWorld, Point) {
        let (dir, db, mut l, _) = new_hunter();
        let g = &l2_bot_ai_planning_core::clan_quest_buffs::GUIDES[0];
        let near = (g.loc_x as i32, g.loc_y as i32, g.loc_z as i32);
        let b = &mut l.bots[0];
        (b.loc_x, b.loc_y, b.loc_z) = (near.0 + 6000, near.1, near.2);
        (b.spot_x, b.spot_y, b.spot_z) = here(b);
        b.level = 25;
        b.karma = 0;
        b.phase = "cold".into();
        b.party_id = None;
        b.next_review_ms = i64::MAX;
        (dir, db, l, near)
    }
    #[test]
    fn guide_has_two_legs_real_blessing_ranks_and_no_remote_kills() {
        let (_dir, _db, mut l, point) = guide_hunter();
        let balance = l.bots[0].adena;
        l.service_hunters(data(), 1000);
        assert_eq!(l.work.guide_visits, 1);
        assert_eq!(l.bots[0].activity, "traveling");
        assert_eq!(l.bots[0].errand.as_ref().unwrap().due, 51000);
        let saved = serde_json::to_vec(&l.bots[0].errand).unwrap();
        l.bots[0].errand = serde_json::from_slice(&saved).unwrap();
        l.service_hunters(data(), 26000);
        assert_eq!(l.bots[0].loc_x, point.0 + 3000);
        assert!(l.bots[0].buffs.active.is_empty());
        l.service_hunters(data(), 51000);
        let b = &l.bots[0];
        assert_eq!(here(b), point);
        assert_eq!(b.activity, "traveling");
        assert_eq!(l.work.guide_blessings, 3);
        assert_eq!(b.buffs.active.len(), 3);
        for (id, rank) in [(1204, 2), (1040, 3), (1086, 2)] {
            assert!(b.buffs.active.iter().any(|e| e.id == id
                && e.level == rank
                && e.source_id == 7598
                && e.expires_at_ms == Some(1251000)));
        }
        assert!(!b.buffs.wants_rebuff(52000));
        l.service_hunters(data(), 101000);
        let b = &l.bots[0];
        assert_eq!(b.activity, "hunting");
        assert_eq!(b.loc_x, point.0 + 6000);
        assert_eq!(b.adena, balance);
        assert_eq!(b.kills, 0);
        assert!(b.next_resolve_ms > 101000);
        assert!(l.bots[0].buffs.expire(1251000));
        assert!(l.bots[0].buffs.wants_rebuff(1251000));
    }
    #[test]
    fn guide_requires_solo_level_and_karma_at_both_edges() {
        let (_dir, _db, mut l, point) = guide_hunter();
        let b = &mut l.bots[0];
        b.party_id = Some("hunt".into());
        assert!(guide::destination(b, 1000).is_none());
        b.party_id = None;
        b.level = 26;
        assert!(guide::destination(b, 1000).is_none());
        b.level = 25;
        b.karma = 1;
        assert!(guide::destination(b, 1000).is_none());
        b.karma = 0;
        b.loc_x = point.0 + 7501;
        assert!(guide::destination(b, 1000).is_none());
        b.loc_x -= 1;
        assert!(guide::destination(b, 1000).is_some());
        l.service_hunters(data(), 1000);
        l.bots[0].level = 26;
        l.service_hunters(data(), 63500);
        assert_eq!(l.work.guide_misses, 1);
        assert!(l.bots[0].buffs.active.is_empty());
    }
    #[test]
    fn visible_arrival_needs_the_guide_and_does_not_fill_vitals() {
        let (_dir, _db, mut l, point) = guide_hunter();
        l.service_hunters(data(), 1000);
        l.bots[0].phase = "hot".into();
        l.service_hunters(data(), 2000);
        l.service_hunters(data(), 54000);
        assert!(l.bots[0].buffs.active.is_empty());
        let b = &mut l.bots[0];
        (b.loc_x, b.loc_y, b.loc_z) = point;
        b.hp = 42.;
        b.mp = 11.;
        l.service_hunters(data(), 55000);
        assert_eq!(l.work.guide_blessings, 3);
        let b = &l.bots[0];
        assert_eq!((b.hp, b.mp), (42., 11.));
        assert_eq!(b.activity, "traveling");
    }

    #[test]
    fn duplicate_books_sell_as_individual_objects_and_only_with_the_wallet() {
        let (_guard, store, mut l, _q) = new_hunter();
        let w = data();
        let mut db = store.lock().unwrap();
        let b = &mut l.bots[0];
        let owner = b.id;
        let old = b.adena;
        let mut sold = Vec::new();
        for (id, n) in [(6397, 12), (7641, 8), (6397, 1)] {
            let wire = &w.item_wire[&id];
            assert!(!wire.stackable);
            let last = n == 1;
            let rows = db
                .add_item(
                    owner,
                    AddItemSpec {
                        self_id: id,
                        amount: n,
                        name: wire.name.clone(),
                        enchant: i16::from(last),
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            for row in rows {
                if !last {
                    sold.push(row.id);
                }
                b.apply_receipt(row);
            }
        }
        assert_eq!(sold.len(), 20);
        db.upsert_bot_life_states(&[bot_life_row(b, 1800)]).unwrap();
        let (slots, load, limit, max) = b.inventory_limits(w).unwrap();
        assert!(l.suppliers.sale_need(b, slots, load, limit, max).1);
        l.suppliers.clearance.sell(w, b, &mut l.work);
        let income = 12 * crate::game_server::shop::sell_unit_price(w, 6397)
            + 8 * crate::game_server::shop::sell_unit_price(w, 7641);
        assert_eq!(l.work.book_sales, 20);
        assert_eq!(b.adena, old + income);
        assert_eq!(b.spare(6397), 1);
        assert_eq!(b.spare(7641), 0);
        let (slots, load, limit, max) = b.inventory_limits(w).unwrap();
        assert!(!l.suppliers.sale_need(b, slots, load, limit, max).1);
        let rows = l.snapshot_rows(&l.bots, 2000);
        let mut before_ack = db.load_items(owner).unwrap();
        l.bots[0].bag.hide_reservations(&mut before_ack);
        assert!(!before_ack.iter().any(|it| sold.contains(&it.id)));
        let changed = sold[17];
        db.set_item_enchant(owner, changed, 1).unwrap();
        assert!(l.commit_snapshot(&mut db, &rows, &[]).is_err());
        assert_eq!(db.load_bot_life_states()[0].adena, old);
        assert_eq!(
            db.load_items(owner)
                .unwrap()
                .iter()
                .filter(|row| sold.contains(&row.id))
                .count(),
            20
        );
        db.set_item_enchant(owner, changed, 0).unwrap();
        l.commit_snapshot(&mut db, &rows, &[]).unwrap();
        assert_eq!(db.load_bot_life_states()[0].adena, old + income);
        let items = db.load_items(owner).unwrap();
        assert!(!items.iter().any(|it| sold.contains(&it.id)));
        assert!(items.iter().any(|it| it.self_id == 6397 && it.enchant == 1));
        assert!(l.bots[0].bag.is_empty());
    }

    #[test]
    fn mission_supplies_buy_only_the_reserved_line_and_cancel_on_a_changed_order() {
        for cancelled in [false, true] {
            let (_guard, _db, mut l, q) = new_hunter();
            let b = &mut l.bots[0];
            b.phase = "cold".into();
            b.clan_id = 90;
            b.extra_stats
                .insert("nativeClanDuty".into(), json!("native_party_9"));
            let before = b.adena;
            l.service_hunters(data(), 2000);
            assert!(
                l.bots[0].errand.is_none(),
                "ordinary shop work cannot borrow this actor"
            );
            let b = &mut l.bots[0];
            assert!(clan_supply(data(), &l.suppliers, b, 3000, 3000));
            assert!(!clan_supply(data(), &l.suppliers, b, 3000, 3100));
            let at = b.errand.as_ref().unwrap().due;
            if cancelled {
                b.extra_stats.remove("nativeClanSupply");
            }
            l.service_hunters(data(), at);
            let b = &l.bots[0];
            let units = b.spare(q.id);
            assert_eq!(units > 0, !cancelled);
            assert_eq!(before - b.adena, units * q.price);
            assert!(b.errand.is_some() && !b.extra_stats.contains_key("nativeClanSupply"));
            assert_eq!(l.work.npc_sales, 0);
            assert_eq!(l.work.storage_fees, 0);
        }
    }

    #[test]
    fn material_party_refills_empty_quivers_then_returns_without_optional_trips() {
        let (_dir, _store, mut l, q) = new_hunter();
        let b = &mut l.bots[0];
        b.kills = 40;
        b.party_id = Some("native_party_190".into());
        b.extra_stats.insert("nativeMaterialContract".into(),
            json!({"partyId":"native_party_190","members":[b.id,98],"itemId":4081,"quota":13}));
        let camp = here(b);
        l.service_hunters(data(), 2000);
        let due = l.bots[0].errand.as_ref().unwrap().due;
        l.service_hunters(data(), due);
        assert!(l.bots[0].spare(q.id) > 0);
        let back = l.bots[0].errand.as_ref().unwrap().due;
        l.service_hunters(data(), back);
        let b = &mut l.bots[0];
        assert_eq!(here(b), camp);
        assert!(b.material_team());
        b.adena = 2_000_000;
        assert!(destination_with(data(), &l.suppliers, b, |_| {
            panic!("new purchase during an active contract");
        }).is_none());
        b.next_review_ms = back + 500;
        l.service_hunters(data(), back + 500);
        assert!(l.bots[0].errand.is_none());
        assert_eq!(l.bots[0].activity, "hunting");
    }

    #[test]
    fn shopping_has_two_legs_and_no_purchase_at_departure_or_while_visible_away() {
        let (_guard, _store, mut world, q) = new_hunter();
        let before = world.bots[0].adena;
        world.service_hunters(data(), 2000);
        let b = &mut world.bots[0];
        assert_eq!(b.activity, "traveling");
        let arrival = b.errand.as_ref().unwrap().due;
        assert!(arrival > 2000);
        assert_eq!(b.adena, before);
        assert!(!b.draw_arrow());
        let mp = b.mp;
        b.phase = "hot".into();
        let position = here(b);
        world.service_hunters(data(), arrival);
        assert_eq!(here(&world.bots[0]), position);
        assert_eq!(world.bots[0].spare(q.id), 0);
        world.bots[0].phase = "cold".into();
        world.service_hunters(data(), arrival + 500);
        let new_arrival = world.bots[0].errand.as_ref().unwrap().due;
        world.service_hunters(data(), new_arrival);
        let b = &mut world.bots[0];
        let n = b.spare(q.id);
        assert!((1..=2000).contains(&n));
        assert_eq!(b.adena + world.work.npc_spent as i64, before);
        assert!(before - b.adena >= q.price * n);
        assert!(b.draw_arrow());
        assert_eq!(b.mp, mp - b.profile.as_ref().unwrap().ammo.bow_mp);
        assert_eq!(b.spare(q.id), n - 1);
        let due = b.errand.as_ref().unwrap().due;
        world.service_hunters(data(), due);
        let b = &world.bots[0];
        assert_eq!(b.activity, "hunting");
        assert!(b.errand.is_none() && b.last_resolved_ms == due);
        assert_eq!(here(b), position);
    }

    #[test]
    fn resume_a_purchase_once_then_restore_the_paid_wallet_and_stack() {
        let (_guard, store, mut world, q) = new_hunter();
        world.service_hunters(data(), 2000);
        let arrival = world.bots[0].errand.as_ref().unwrap().due;
        let halfway = (arrival + 2000) / 2;
        world.service_hunters(data(), halfway);
        let at = here(&world.bots[0]);
        assert!(at.0 > q.at.0 && at.0 < q.at.0 + 4000);
        let rows = world.snapshot_rows(&world.bots, halfway);
        world
            .commit_snapshot(&mut store.lock().unwrap(), &rows, &[])
            .unwrap();
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.max_bots = 1;
        let mut restored = LivingWorld::default();
        restored.initialize(data(), &cfg, &store, halfway);
        assert_eq!(here(&restored.bots[0]), at);
        restored.service_hunters(data(), arrival);
        let b = &restored.bots[0];
        assert!(b.spare(q.id) > 0 && b.errand.as_ref().unwrap().seller.is_none());
        let wallet = b.adena;
        let amount = b.spare(q.id);
        restored.save_on_close(data(), &store, arrival);
        let mut saved = LivingWorld::default();
        saved.initialize(data(), &cfg, &store, arrival + 1);
        saved.service_hunters(data(), arrival + 1000);
        let b = &saved.bots[0];
        assert_eq!((b.spare(q.id), b.adena), (amount, wallet));
        assert_eq!(saved.work.npc_spent, 0);
    }

    #[test]
    fn accelerated_restart_preserves_remaining_walk_and_order_once() {
        let (_guard, store, mut world, q) = new_hunter();
        let start = 9_000_000;
        world.service_hunters(data(), start);
        let arrival = world.bots[0].errand.as_ref().unwrap().due;
        let saved = (arrival + start) / 2;
        world.service_hunters(data(), saved);
        let at = here(&world.bots[0]);
        let money = world.bots[0].adena;
        world.bots[0]
            .extra_stats
            .insert("nativeRaidCooldownUntil".into(), json!(saved + 50_000));
        world.initialized = true;
        world.save_on_close(data(), &store, saved);
        for scale in [1., 100.] {
            let mut cfg = SimulationConfig::default();
            cfg.bot_population.enabled = true;
            cfg.bot_population.max_bots = 1;
            cfg.world_time_scale = scale;
            let mut restored = LivingWorld::default();
            let now = 100_000;
            restored.initialize(data(), &cfg, &store, now);
            let b = &restored.bots[0];
            assert_eq!(here(b), at);
            assert_eq!(b.extra_stats["nativeRaidCooldownUntil"], now + 50_000);
            let due = now + (arrival - saved);
            assert_eq!(b.errand.as_ref().unwrap().due, due);
            restored.service_hunters(data(), now);
            assert_eq!(here(&restored.bots[0]), at);
            assert_eq!(restored.bots[0].adena, money);
            restored.service_hunters(data(), due);
            let b = &restored.bots[0];
            assert!(b.spare(q.id) > 0 && b.adena < money);
            let spent = restored.work.npc_spent;
            restored.service_hunters(data(), due + 1);
            assert_eq!(restored.work.npc_spent, spent);
        }
    }

    #[test]
    fn legacy_future_departure_never_uses_placeholder_coordinates() {
        let (_guard, _store, mut world, _q) = new_hunter();
        let start = 9_000_000;
        let org = here(&world.bots[0]);
        world.service_hunters(data(), start);
        let duration = world.bots[0].errand.as_ref().unwrap().due - start;
        world.service_hunters(data(), start - 1000);
        let b = &mut world.bots[0];
        assert_eq!(here(b), org);
        (b.loc_x, b.loc_y, b.loc_z) = (0, 0, 0);
        resume(b, 500, 2000);
        let t = b.errand.as_ref().unwrap();
        assert_eq!((t.start, t.due), (500, 500 + duration));
        assert_eq!(here(b), org);
        assert_eq!(world.work.npc_spent, 0);
    }

    #[test]
    fn ruins_supply_trip_uses_tiramisa_and_preserves_the_order_across_restart() {
        let (_guard, _store, mut l, _q) = new_hunter();
        let b = &mut l.bots[0];
        let cave = (46748, 245762, -6505);
        let shop = (-83789, 240799, -3717);
        (b.loc_x, b.loc_y, b.loc_z) = cave;
        let route = Route::town(b, cave, shop, false).unwrap();
        assert!(route.duration < routes::run(b, cave, shop) / 2);
        assert_eq!(route.fee(), 0);
        assert!(!route.scroll());
        assert!(Route::town(b, cave, shop, true).unwrap().scroll());
        let wallet = b.adena;
        // Model a legacy order already moving across the sea.
        assert!(depart(b, shop, Some(Seller::Npc(7003)), Route::walk(b, cave, shop), 1000));
        b.loc_x = 1234;
        resume(b, 2000, 500);
        let mut t = b.errand.take().unwrap();
        assert!(matches!(t.seller, Some(Seller::Npc(7003))));
        let via = t.via.unwrap();
        assert_eq!(via.gate, (49328, 248416, -5952));
        assert_eq!(here(b), cave);
        let at = t.start + via.lead + via.transit;
        assert!(!arrive(b, &mut t, at - 1, &mut l.work));
        assert_eq!(here(b), via.gate);
        assert!(!arrive(b, &mut t, at, &mut l.work));
        assert_eq!(here(b), (-113329, 235327, -3653));
        let due = t.due;
        assert!(arrive(b, &mut t, due, &mut l.work));
        assert_eq!((here(b), b.adena), (shop, wallet));
    }

    #[test]
    fn ruins_field_trip_visits_siff_after_the_village_gate() {
        let (_guard, _store, mut l, _q) = new_hunter();
        let b = &mut l.bots[0];
        let cave = (46748, 245762, -6505);
        (b.loc_x, b.loc_y, b.loc_z) = (-84108, 244604, -3728);
        march(b, cave, 1000);
        let mut t: Errand = serde_json::from_value(serde_json::to_value(b.errand.take()).unwrap()).unwrap();
        let first = t.via.unwrap();
        let at = t.start + first.lead + first.transit;
        assert!(!arrive(b, &mut t, at, &mut l.work));
        assert_eq!(here(b), (-112367, 234703, -3688));
        let second = t.via.unwrap();
        assert_eq!(second.gate, (-113490, 235526, -3646));
        let next = t.start + second.lead + second.transit;
        assert!(!arrive(b, &mut t, next, &mut l.work));
        assert_eq!(here(b), (48736, 248463, -6162));
        let due = t.due;
        assert!(arrive(b, &mut t, due, &mut l.work));
        assert_eq!(here(b), cave);
        assert_eq!(l.work.field_transfers, 2);
        assert!(Route::field(b, cave, (45000, 249000, -6400)).via.is_none());
    }

    #[test]
    fn visible_ruins_travel_requires_both_gatekeepers_even_after_the_deadline() {
        let (_guard, _store, mut l, _q) = new_hunter();
        let b = &mut l.bots[0];
        b.phase = "hot".into();
        let town = (-83789, 240799, -3717);
        (b.loc_x, b.loc_y, b.loc_z) = town;
        march(b, (46748, 245762, -6505), 1000);
        let mut t = b.errand.take().unwrap();
        let due = t.due;
        assert!(!arrive(b, &mut t, due, &mut l.work));
        assert_eq!(here(b), town);
        (b.loc_x, b.loc_y, b.loc_z) = t.via.unwrap().gate;
        assert!(!arrive(b, &mut t, due + 1000, &mut l.work));
        let outside = here(b);
        assert_eq!(outside, (-112367, 234703, -3688));
        let late = t.due + 1000;
        assert!(!arrive(b, &mut t, late, &mut l.work));
        assert_eq!(here(b), outside);
        (b.loc_x, b.loc_y, b.loc_z) = t.via.unwrap().gate;
        assert!(!arrive(b, &mut t, late + 1000, &mut l.work));
        assert_eq!(here(b), (48736, 248463, -6162));
    }

    const GIRAN: Point = (86_396, 147_904, -3400);

    #[test]
    fn friend_pause_then_reopen_preserves_paid_travel_and_new_income_without_catchup() {
        let (_guard, store, mut l, _) = new_hunter();
        let b = &mut l.bots[0];
        b.adena = 100_000;
        let q = l.suppliers.nearest(b, SCROLL).unwrap();
        assert_eq!(purchase(data(), b, &mut l.work, q, 1), 1);
        let before = b.spare(SCROLL);
        (b.loc_x, b.loc_y, b.loc_z) = (24631, 142885, -2704);
        let origin = here(b);
        let route = Route::town(b, origin, GIRAN, true).unwrap();
        b.adena = 100_000;
        let now = 1_000_000;
        assert!(depart(b, GIRAN, Some(Seller::Npc(0)), route, now));
        assert_eq!((b.adena, b.spare(SCROLL)), (91_900, before - 1));
        let id = b.id;
        let remaining = b.errand.as_ref().unwrap().due - (now + 1000);
        crate::game_server::bots::living_world::const_party::reserve(
            &mut l,
            999,
            id,
            &[id],
            now + 1000,
        );
        let b = &mut l.bots[0];
        assert!(b.errand.is_none());
        b.activity = "party_companion".into();
        b.phase = "hot".into();
        b.loc_x = 0;
        b.adena += 777;
        l.initialized = true;
        l.save_on_close(data(), &store, now + 51_000);
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.max_bots = 1;
        let mut back = LivingWorld::default();
        let reboot = 40_000;
        back.initialize(data(), &cfg, &store, reboot);
        let b = &back.bots[0];
        assert_eq!(b.activity, "traveling");
        assert_eq!(here(b), origin);
        let trip = b.errand.as_ref().unwrap();
        assert_eq!(trip.due, reboot + remaining);
        assert_eq!(trip.start, reboot - 1000);
        assert!(!b.extra_stats.contains_key("nativeConstParty"));
        assert_eq!((b.adena, b.spare(SCROLL)), (92_677, before - 1));
        let via = trip.via.unwrap();
        let landing = trip.start + via.lead + via.transit;
        back.service_hunters(data(), landing - 500);
        assert_eq!(back.work.gatekeeper_fares, 0);
        back.service_hunters(data(), landing);
        assert_eq!(back.work.gatekeeper_fares, 8100);
        let b = &back.bots[0];
        assert_eq!((b.adena, b.spare(SCROLL)), (92_677, before - 1));
    }

    #[test]
    fn dion_to_giran_scroll_and_fare_are_atomic_and_survive_an_earlier_epoch() {
        let (_guard, store, mut world, _q) = new_hunter();
        let b = &mut world.bots[0];
        b.adena = 100_000;
        let q = world.suppliers.nearest(b, SCROLL).unwrap();
        assert_eq!(purchase(data(), b, &mut world.work, q, 1), 1);
        let before = b.spare(SCROLL);
        (b.loc_x, b.loc_y, b.loc_z) = (24631, 142885, -2704);
        let origin = here(b);
        let route = Route::town(b, origin, GIRAN, true).unwrap();
        assert_eq!(route.fee(), 8100);
        assert!(route.scroll());
        b.adena = 8099;
        let now = 1_000_000;
        assert!(!depart(b, GIRAN, Some(Seller::Npc(0)), route, now));
        assert_eq!((b.adena, b.spare(SCROLL)), (8099, before));
        assert!(b.errand.is_none());
        b.adena = 100_000;
        assert!(depart(b, GIRAN, Some(Seller::Npc(0)), route, now));
        assert_eq!((b.adena, b.spare(SCROLL)), (91_900, before - 1));
        world.service_hunters(data(), now + 21_000);
        assert_eq!(here(&world.bots[0]), origin);
        world.initialized = true;
        world.save_on_close(data(), &store, now + 21_000);
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.max_bots = 1;
        let mut l = LivingWorld::default();
        l.initialize(data(), &cfg, &store, 50_000);
        l.service_hunters(data(), 53_000);
        assert_eq!(here(&l.bots[0]), origin);
        l.service_hunters(data(), 54_000);
        let b = &l.bots[0];
        assert_eq!(here(b), (83396, 147904, -3400));
        assert!(b.errand.as_ref().unwrap().via.is_none());
        assert_eq!((b.adena, b.spare(SCROLL)), (91_900, before - 1));
        assert_eq!((l.work.gatekeeper_fares, l.work.travel_scrolls), (8100, 1));
        l.save_on_close(data(), &store, 54_000);
        let mut second = LivingWorld::default();
        second.initialize(data(), &cfg, &store, 54_000);
        let b = &mut second.bots[0];
        let mut trip = b.errand.take().unwrap();
        assert!(trip.via.is_none());
        let end = trip.due;
        assert!(arrive(b, &mut trip, end, &mut second.work));
        assert_eq!(here(b), GIRAN);
        assert_eq!((b.adena, b.spare(SCROLL)), (91_900, before - 1));
        assert_eq!(second.work.gatekeeper_fares, 0);
    }

    #[test]
    fn a_visible_walker_must_reach_the_gate_and_the_destination() {
        let (_guard, _store, mut world, _q) = new_hunter();
        let b = &mut world.bots[0];
        b.adena = 100_000;
        b.phase = "hot".into();
        (b.loc_x, b.loc_y, b.loc_z) = (17631, 142885, -2704);
        let origin = here(b);
        let route = Route::town(b, origin, GIRAN, false).unwrap();
        assert!(!route.scroll());
        assert!(depart(b, GIRAN, Some(Seller::Npc(0)), route, 1000));
        let mut trip = b.errand.take().unwrap();
        let end = trip.due;
        let gate = trip.via.unwrap().gate;
        assert_eq!((b.target_x, b.target_y, b.target_z), gate);
        assert!(!arrive(b, &mut trip, end, &mut world.work));
        assert_eq!(here(b), origin);
        (b.loc_x, b.loc_y, b.loc_z) = gate;
        assert!(!arrive(b, &mut trip, end + 500, &mut world.work));
        assert_eq!(here(b), (83396, 147904, -3400));
        assert_eq!((b.target_x, b.target_y, b.target_z), GIRAN);
        b.phase = "cold".into();
        assert!(!arrive(b, &mut trip, end + 1000, &mut world.work));
        let final_at = trip.due;
        assert!(arrive(b, &mut trip, final_at, &mut world.work));
        assert_eq!((b.adena, here(b)), (91_900, GIRAN));
    }

    #[test]
    fn free_hunting_transfer_keeps_the_last_run_and_karma_forces_walking() {
        let (_guard, _store, mut world, _q) = new_hunter();
        let b = &mut world.bots[0];
        (b.loc_x, b.loc_y, b.loc_z) = (15631, 142885, -2704);
        let origin = here(b);
        let money = b.adena;
        let count = b.spare(SCROLL);
        march(b, GIRAN, 1000);
        let mut trip = b.errand.take().unwrap();
        let via = trip.via.unwrap();
        let at = trip.start + via.lead + via.transit;
        assert!(!arrive(b, &mut trip, at, &mut world.work));
        assert_eq!(here(b), via.landing);
        let end = trip.due;
        assert!(arrive(b, &mut trip, end, &mut world.work));
        assert_eq!((b.adena, b.spare(SCROLL), here(b)), (money, count, GIRAN));
        assert_eq!(world.work.field_transfers, 1);
        b.karma = 100;
        assert!(Route::town(b, origin, GIRAN, true).is_none());
        assert!(Route::field(b, origin, GIRAN).via.is_none());
    }

    #[test]
    fn funds_weight_and_karma_block_orders() {
        let (_guard, _, mut w, q) = new_hunter();
        let b = &mut w.bots[0];
        b.karma = 10;
        assert!(destination(data(), &w.suppliers, b).is_none());
        b.karma = 0;
        b.adena = q.price - 1;
        assert_eq!(purchase(data(), b, &mut w.work, q, 50), 0);
        b.adena = q.price * 7;
        assert_eq!(quantity(data(), b, q.id, q.price, 50), 7);
        b.profile.as_mut().unwrap().max_load = 1.;
        assert_eq!(purchase(data(), b, &mut w.work, q, 7), 0);
        assert_eq!(b.adena, q.price * 7);
        assert_eq!(w.work.npc_spent, 0);
    }

    fn workshop() -> (
        TempDirGuard,
        Arc<Mutex<WorldStore>>,
        LivingWorld,
        SimulationConfig,
        Offer,
    ) {
        let (guard, store, mut living, _) = new_hunter();
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.max_bots = 2;
        let mut crafter = make_bot_with_class(
            data(),
            &[],
            &store,
            132,
            "dwarf",
            132,
            Some(40),
            1000,
            78,
            Some(57),
            None,
            None,
        )
        .unwrap();
        assert_eq!(crafter.class_id, 57);
        crafter.race = 4;
        crafter.activity = "crafting".into();
        crafter
            .extra_stats
            .insert("craftShop".into(), json!({"open":true}));
        crafter.town = "Giran".into();
        crafter.current_region = "Giran".into();
        (crafter.loc_x, crafter.loc_y, crafter.loc_z) = (82672, 148608, -3472);
        let b = &mut living.bots[0];
        let p = b.profile.as_mut().unwrap();
        p.ammo.rank = "d";
        p.ammo.soul = 2;
        p.ammo.arrow = 0;
        b.role = "fighter".into();
        b.adena = 500_000;
        b.kills = 3;
        b.current_region = "Giran".into();
        b.loc_x = crafter.loc_x + 4000;
        b.loc_y = crafter.loc_y;
        b.loc_z = crafter.loc_z;
        (b.spot_x, b.spot_y, b.spot_z) = here(b);
        living.add_bot(crafter);
        living.refresh_workshops(data(), &cfg, 1100);
        let q = living
            .suppliers
            .workshops
            .quote(&living.bots[0], 1463)
            .expect("D crafter offer");
        assert_eq!(q.supplier, Some(living.bots[1].id));
        assert!(
            living
                .suppliers
                .workshops
                .quote(&living.bots[0], 1467)
                .is_none(),
            "S is beyond this crafter's skill"
        );
        assert_eq!(
            destination(data(), &living.suppliers, &living.bots[0])
                .unwrap()
                .supplier,
            q.supplier
        );
        (guard, store, living, cfg, q)
    }

    fn questing(b: &mut BotState) {
        b.phase = "cold".into();
        b.clan_id = 77;
        b.ambition = ambition::Journal::restore(
            Some(json!({
                "clan":77,"attempt":1,"cond":5,"active":true,"progress":1,"retry":0
            })),
            1,
            0,
        );
        assert!(b.on_ambition());
    }

    #[test]
    fn quest_outfitting_uses_real_workshop_stock_and_does_not_return_to_the_old_spot() {
        let (_dir, _store, mut l, _, q) = workshop();
        let b = &mut l.bots[0];
        questing(b);
        let mut next = 0;
        let wallet = b.adena;
        assert!(quest_supply(data(), &mut l.suppliers, b, &mut next, 2000));
        assert_eq!(b.spare(q.id), 0);
        assert_eq!(next, 2);
        let due = b.errand.as_ref().unwrap().due;
        let before = l.bots[1].spare(q.id);
        l.service_hunters(data(), due);
        let b = &l.bots[0];
        assert_eq!(b.spare(q.id), 3000);
        assert_eq!(l.bots[1].spare(q.id), before - 3000);
        assert_eq!(b.adena, wallet - 3000 * q.price);
        assert_eq!(b.activity, "ambition");
        assert!(b.errand.is_none());
        assert_eq!(here(b), q.at);
    }

    #[test]
    fn quest_outfitting_never_retries_a_stale_order_or_buys_unavailable_shots() {
        let (_dir, _store, mut l, mut cfg, q) = workshop();
        let b = &mut l.bots[0];
        questing(b);
        let mut next = 0;
        assert!(quest_supply(data(), &mut l.suppliers, b, &mut next, 2000));
        let due = b.errand.as_ref().unwrap().due;
        let wallet = b.adena;
        cfg.bot_population.static_shots_disabled = true;
        l.refresh_workshops(data(), &cfg, 3000);
        l.service_hunters(data(), due);
        assert_eq!(l.work.workshop_misses, 1);
        cfg.bot_population.static_shots_disabled = false;
        l.refresh_workshops(data(), &cfg, due + 1);
        let b = &mut l.bots[0];
        assert_eq!(b.spare(q.id), 0);
        assert_eq!(b.adena, wallet);
        assert_eq!(b.activity, "ambition");
        quest_supply(data(), &mut l.suppliers, b, &mut next, due + 500);
        assert_eq!(next, 3);
        assert_ne!(
            b.errand.as_ref().and_then(|e| e.purchase_item()),
            Some(q.id)
        );
    }

    #[test]
    fn quest_pays_at_the_arrow_shop_and_skips_orders_beyond_the_wallet() {
        let (_dir, _store, mut l, q) = new_hunter();
        let b = &mut l.bots[0];
        questing(b);
        b.adena = q.price;
        let mut next = 0;
        assert!(!quest_supply(data(), &mut l.suppliers, b, &mut next, 2000));
        assert!(b.errand.is_none());
        b.adena = q.price * 750;
        let mut next = 0;
        assert!(quest_supply(data(), &mut l.suppliers, b, &mut next, 3000));
        let due = b.errand.as_ref().unwrap().due;
        assert_eq!(b.spare(q.id), 0);
        l.service_hunters(data(), due);
        let b = &l.bots[0];
        assert_eq!(b.spare(q.id), 750);
        assert_eq!(b.adena, 0);
        assert_eq!(b.activity, "ambition");
    }

    #[test]
    fn consign_only_craftable_shots_and_buy_at_arrival() {
        let (_dir, store, mut w, mut cfg, q) = workshop();
        let original = w.bots[1].spare(q.id);
        let cost = w.bots[1].extra_stats["gnomeStock"]["1463"]["cost"]
            .as_i64()
            .unwrap();
        let total = w.bots[1].adena + w.bots[0].adena;
        assert!((3000..=20000).contains(&original));
        let (_, load, _, max) = w.bots[1].inventory_limits(data()).unwrap();
        assert!(load < 0.5 * max);
        w.refresh_workshops(data(), &cfg, 1200);
        assert_eq!(w.bots[1].spare(q.id), original);
        w.service_hunters(data(), 2000);
        let trip = w.bots[0].errand.as_ref().unwrap();
        assert!(matches!(trip.seller, Some(Seller::Workshop(_))));
        assert_eq!(w.bots[0].spare(q.id), 0);
        let now = trip.due;
        w.service_hunters(data(), now);
        assert_eq!(w.work.workshop_trades, 1);
        assert_eq!(w.bots[0].spare(q.id), 3000);
        assert_eq!(w.bots[0].adena, 500_000 - q.price * 3000);
        assert_eq!(w.bots[1].spare(q.id), original - 3000);
        assert_eq!(w.bots[1].adena + w.bots[0].adena, total - cost * 3000);
        assert_eq!(
            w.bots[1].extra_stats["gnomeStock"]["1463"]["owed"],
            original - 3000
        );
        assert_eq!(w.work.consignment_paid, 3000 * cost as u64);
        w.next_persist_ms = i64::MAX;
        assert!(w.schedule_checkpoint(&store, now));
        assert!(w.atomic_rows.is_empty());
        let rows = store.lock().unwrap().load_bot_life_states();
        assert_eq!(rows.len(), 2);
        for b in &w.bots {
            let row = rows.iter().find(|r| r.character_id == b.id).unwrap();
            assert_eq!(row.adena, b.adena);
            let db_count: i64 = store
                .lock()
                .unwrap()
                .load_items(b.id)
                .unwrap()
                .into_iter()
                .filter(|i| i.self_id == q.id)
                .map(|i| i.amount)
                .sum();
            assert_eq!(db_count, b.spare(q.id));
        }
        cfg.bot_population.static_shots_disabled = true;
        w.refresh_workshops(data(), &cfg, now + 1);
        assert!(w.suppliers.workshops.quote(&w.bots[0], q.id).is_none());
        assert_eq!(w.bots[1].spare(q.id), original - 3000);
    }

    fn load_stack(db: &mut WorldStore, b: &mut BotState, id: u32, n: i64) -> i64 {
        b.kills = 0;
        let mut rows = db
            .add_item(
                b.id,
                AddItemSpec {
                    self_id: id,
                    name: data().item_wire[&id].name.clone(),
                    amount: n,
                    enchant: 0,
                    slot: 0,
                    stackable: data().item_wire[&id].stackable,
                },
            )
            .unwrap();
        let row = rows.pop().unwrap();
        let oid = row.id;
        b.apply_receipt(row);
        oid
    }

    #[test]
    fn owned_shots_use_a_paid_scroll_real_scrap_delivered_ore_and_shared_mp() {
        let (_dir, store, mut l, cfg, q) = workshop();
        let w = data();
        l.bots[1].adena = 5_000_000;
        let buyer = l.bots[1].id;
        let seller = l.bots[0].id;
        let mut db = store.lock().unwrap();
        load_stack(&mut db, &mut l.bots[0], 1804, 1);
        let opening = l.bots[1].adena + l.bots[0].adena;
        db.upsert_bot_life_states(&l.snapshot_rows(&l.bots, 1300))
            .unwrap();
        drop(db);
        l.rebuild_bids(w, &cfg);
        assert!(
            l.suppliers.bids.materials().any(|id| id == 1804),
            "shop {:?} ore {:?} targets {:?}",
            l.bots[1].extra_stats["gnomeStock"]["1463"],
            l.suppliers.towns["Giran"].supplies.get(&1785),
            l.suppliers.workshops.targets
        );
        l.visit_suppliers(w, Some(&store), 2000);
        let due = l.bots[0].errand.as_ref().expect("heading to teach").due;
        l.visit_suppliers(w, Some(&store), due);
        assert_eq!(l.work.recipe_purchases, 1);
        assert_eq!(l.bots[0].spare(1804), 0);
        assert_eq!(l.bots[0].adena + l.bots[1].adena, opening);
        let mut db = store.lock().unwrap();
        l.bots[1].bag.edits.push(AddItemSpec {
            self_id: 999999,
            amount: -1,
            stackable: true,
            slot: 0,
            enchant: 0,
            name: String::new(),
        });
        let rows = l.snapshot_rows(&l.bots, due + 10);
        assert!(l.commit_snapshot(&mut db, &rows, &[]).is_err());
        assert!(db.fetch_character_recipes(buyer).is_empty());
        assert!(
            db.load_items(seller)
                .unwrap()
                .iter()
                .any(|it| it.self_id == 1804)
        );
        l.bots[1].bag.edits.pop();
        l.commit_snapshot(&mut db, &rows, &[]).unwrap();
        assert_eq!(
            db.fetch_character_recipes(buyer),
            vec![(20, "dwarven".into())]
        );
        assert!(
            !db.load_items(seller)
                .unwrap()
                .iter()
                .any(|it| it.self_id == 1804)
        );
        l.suppliers.production = production::Workshop::build(w);
        l.suppliers.restore_recipes(&db);
        assert!(!l.suppliers.production.learn(&mut l.bots[1], 1804, 20));
        let b = &mut l.bots[1];
        let skills = &mut b.profile.as_mut().unwrap().kit.skills;
        skills.retain(|s| s.0 != 248);
        l.rebuild_bids(w, &cfg);
        assert!(
            !l.suppliers
                .bids
                .materials()
                .any(|id| id == 1458 || id == 1804)
        );
        l.bots[1]
            .profile
            .as_mut()
            .unwrap()
            .kit
            .skills
            .push((248, 1, true));
        l.rebuild_bids(w, &cfg);
        assert!(l.suppliers.bids.materials().any(|id| id == 1458));
        let (&piece, rule) = l
            .suppliers
            .production
            .scrap
            .iter()
            .filter(|(i, r)| {
                r.crystal == 1458
                    && r.yield_count >= 4
                    && r.yield_count <= 100
                    && crate::game_server::shop::sell_unit_price(w, **i)
                        < crate::game_server::shop::sell_unit_price(w, 1458) * 6 / 5 * r.yield_count
            })
            .min_by_key(|(i, _)| **i)
            .unwrap();
        let amount = rule.yield_count;
        let b = &mut l.bots[0];
        b.activity = "hunting".into();
        b.errand = None;
        b.next_review_ms = 1;
        (b.loc_x, b.loc_y, b.loc_z) = (q.at.0 + 4000, q.at.1, q.at.2);
        let object = load_stack(&mut db, b, piece, 1);
        drop(db);
        // The unit bid is affordable but the entire item's yield is not.
        let funds = l.bots[1].adena;
        l.bots[1].adena = crate::game_server::shop::sell_unit_price(w, 1458) * 6 / 5 * amount - 1;
        l.rebuild_bids(w, &cfg);
        assert!(l.suppliers.bids.materials().any(|id| id == 1458));
        assert!(
            l.suppliers
                .bids
                .delivery(w, &l.bots[0], &l.suppliers.production, false)
                .is_none()
        );
        l.bots[1].adena = funds;
        l.rebuild_bids(w, &cfg);
        let second = due + 1000;
        l.visit_suppliers(w, Some(&store), second);
        let due = l.bots[0].errand.as_ref().expect("heading to recycle").due;
        l.visit_suppliers(w, Some(&store), due);
        assert_eq!(l.work.recycled_pieces, 1);
        assert_eq!(l.bots[1].spare(1458), amount);
        assert_eq!(l.bots[0].adena + l.bots[1].adena, opening);
        l.rebuild_bids(w, &cfg);
        let t = &l.suppliers.towns["Giran"];
        let ore = t.supplies[&1785];
        let b = &mut l.bots[0];
        (b.loc_x, b.loc_y, b.loc_z) = ore.at;
        b.errand = None;
        b.activity = "traveling".into();
        let bid = l
            .suppliers
            .bids
            .pickup(
                w,
                b,
                &mut l.work,
                &t.ores[&(ore.npc, ore.at)],
                &l.suppliers.production,
            )
            .expect("pickup");
        let ore_count = b.spare(1785);
        assert!(ore_count >= 6);
        assert_eq!(
            l.bots[0].adena + l.bots[1].adena,
            opening - ore.price * ore_count
        );
        let b = &mut l.bots[0];
        (b.loc_x, b.loc_y, b.loc_z) = q.at;
        assert_eq!(
            l.supply_material(w, Some(&store), 0, bid, due + 2000),
            Ok(ore_count)
        );
        assert_eq!(l.bots[0].spare(1785), 0);
        assert_eq!(l.bots[1].spare(1785), ore_count);
        assert_eq!(
            l.bots[0].adena + l.bots[1].adena,
            opening - ore.price * ore_count
        );
        let original = l.bots[1].spare(1463);
        let debt = l.bots[1].extra_stats["gnomeStock"]["1463"]["owed"]
            .as_i64()
            .unwrap();
        let target = original + 3000;
        let b = &mut l.bots[1];
        let offer = l2_bot_economy_core::merchant_stock::CrafterOffer {
            self_id: 1463,
            price: 5.,
            ceiling: 9.,
            recipe_level: 2.,
            grade: None,
            group: "".to_string(),
        };
        let lines = [offer];
        let goals = HashMap::from([(1463, target as f64)]);
        b.mp = 39.;
        let supply = &l.suppliers.production;
        assert_eq!(supply.make(w, b, &mut l.work, &goals, &lines), None);
        b.mp = 82.;
        assert_eq!(supply.make(w, b, &mut l.work, &goals, &lines), Some(1463));
        assert_eq!(b.mp, 2.);
        assert_eq!(b.spare(1463), original + 312);
        assert_eq!(b.spare(1785), ore_count - 6);
        assert_eq!(b.spare(1458), amount - 2);
        assert_eq!(b.extra_stats["gnomeStock"]["1463"]["owed"], debt);
        let mut db = store.lock().unwrap();
        let rows = l.snapshot_rows(&l.bots, due + 3000);
        l.commit_snapshot(&mut db, &rows, &[]).unwrap();
        assert!(
            !db.load_items(seller)
                .unwrap()
                .iter()
                .any(|it| it.id == object)
        );
        let items = db.load_items(buyer).unwrap();
        let saved = |id| {
            items
                .iter()
                .filter(|it| it.self_id == id)
                .map(|it| it.amount)
                .sum::<i64>()
        };
        assert_eq!(
            (saved(1785), saved(1458), saved(1463)),
            (ore_count - 6, amount - 2, original + 312)
        );
    }

    #[test]
    fn funded_material_order_matches_custody_price_and_revision_only_at_arrival() {
        use crate::persistence::stalls::Delivery;
        let (_dir, store, mut l, cfg, q) = workshop();
        let mut db = store.lock().unwrap();
        let object = load_stack(&mut db, &mut l.bots[0], 1864, 100);
        let seller = l.bots[0].id;
        let wallet = l.bots[0].adena;
        let b = &mut l.bots[1];
        b.activity = "merchant".into();
        b.merchant_title = Some("Stem".into());
        b.extra_stats.remove("craftShop");
        b.extra_stats.remove("gnomeStock");
        b.bag = Bag::default();
        let buyer = b.id;
        b.adena = 500_000;
        db.upsert_bot_life_states(&l.snapshot_rows(&l.bots, 1500))
            .unwrap();
        let opened = db
            .open_bot_afk_trade_shop(
                &NewAfkTradeShopSpec {
                    owner_id: buyer,
                    store_type: 3,
                    title: "Stem".into(),
                    town: "Giran".into(),
                    loc_x: q.at.0,
                    loc_y: q.at.1,
                    loc_z: q.at.2,
                    head: 0,
                    package_sale: false,
                    escrow_adena: 10_000,
                    owner_adena_snapshot: Some(500_000),
                    lines: vec![NewAfkTradeLineSpec {
                        self_id: 1864,
                        name: data().item_wire[&1864].name.clone(),
                        count: 20,
                        price: 500,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    }],
                },
                1500,
            )
            .unwrap();
        let a = opened.shop;
        let fill = |price, filled| Delivery {
            seller,
            wallet,
            buyer,
            shop: a.id,
            revision: a.revision,
            line: a.lines[0].id,
            id: 1864,
            object,
            count: 20,
            price,
            filled,
        };
        assert!(db.deliver_to_buy_shop(fill(400, true), 1550).is_err());
        assert!(db.deliver_to_buy_shop(fill(500, false), 1551).is_err());
        let replay = fill(500, true);
        let b = &mut l.bots[1];
        b.adena = opened.owner_adena;
        assert_eq!(b.adena, 490_000);
        b.afk_shop = Some(AfkBotShop {
            city: None,
            shop_id: a.id,
            store_type: 3,
            title: a.title,
            package_sale: false,
            escrow_adena: 10_000,
            revision: a.revision,
            lines: a.lines,
        });
        drop(db);
        l.rebuild_bids(data(), &cfg);
        l.visit_suppliers(data(), Some(&store), 2000);
        let trip = l.bots[0].errand.as_ref().unwrap();
        let bid = trip.bid().unwrap();
        let due = trip.due;
        assert!(
            l.supply_material(data(), Some(&store), 0, bid, 2001)
                .is_err()
        );
        l.rebuild_bids(data(), &cfg);
        assert_eq!(l.bots[0].spare(1864), 100);
        l.atomic_rows.insert(seller, 1);
        l.visit_suppliers(data(), Some(&store), due);
        assert_eq!(l.bots[0].errand.as_ref().unwrap().bid(), Some(bid));
        l.atomic_rows.clear();
        l.visit_suppliers(data(), Some(&store), due + 500);
        assert_eq!(l.work.bid_escrow_trades, 1);
        assert!(l.bots[1].afk_shop.is_none());
        assert_eq!(l.bots[0].spare(1864), 80);
        assert_eq!(l.bots[0].adena, wallet + 10000);
        let mut db = store.lock().unwrap();
        assert!(db.deliver_to_buy_shop(replay, due + 501).is_err());
        assert!(db.load_active_afk_trade_shops().unwrap().is_empty());
        let sum = |owner, id| {
            db.load_items(owner)
                .unwrap()
                .iter()
                .filter(|i| i.self_id == id)
                .map(|i| i.amount)
                .sum::<i64>()
        };
        assert_eq!(
            (sum(seller, 1864), sum(buyer, 1864), sum(seller, 57)),
            (80, 20, 0)
        );
        assert_eq!(
            db.load_bot_life_states()
                .iter()
                .find(|b| b.character_id == seller)
                .unwrap()
                .adena,
            wallet + 10_000
        );
    }

    #[test]
    fn crafter_buys_only_materials_in_demand_and_stops_after_closure() {
        let (_dir, store, mut l, mut cfg, _q) = workshop();
        // Shot production has its own continuous demand for 1785, 3031 and 1804.
        // Isolate recipe demand from the permanent shot queue.
        cfg.bot_population.static_shots_disabled = true;
        l.bots[1].extra_stats.remove("gnomeStock");
        let recipes = l.suppliers.workshops.catalog.bid_recipes(9.);
        let b = &mut l.bots[1];
        b.adena = 1_000_000;
        b.level = 75;
        let skills = &mut b.profile.as_mut().unwrap().kit.skills;
        skills.retain(|s| s.0 != 172);
        skills.push((172, 9, false));
        l.rebuild_bids(data(), &cfg);
        assert!(!l.suppliers.bids.materials().any(|id| {
            data()
                .static_world
                .get_item_meta(id)
                .is_some_and(|m| m.kind == "Other.Material")
        }));
        let stock = recipes
            .iter()
            .take(20)
            .map(|r| {
                (
                    r.product_id.to_string(),
                    json!({"cost":1000,"ceiling":2000,"owed":1}),
                )
            })
            .collect();
        l.bots[1]
            .extra_stats
            .insert("gnomeStock".into(), Value::Object(stock));
        l.rebuild_bids(data(), &cfg);
        let id = l
            .suppliers
            .bids
            .materials()
            .filter(|&id| {
                data()
                    .static_world
                    .get_item_meta(id)
                    .is_some_and(|m| m.kind == "Other.Material")
            })
            .min()
            .expect("recipe demand");
        load_stack(&mut store.lock().unwrap(), &mut l.bots[0], id, 10);
        let original = l.bots[1].spare(id);
        let wallet = l.bots[0].adena;
        let funds = l.bots[1].adena;
        l.visit_suppliers(data(), Some(&store), 2000);
        let trip = l.bots[0].errand.as_ref().unwrap();
        let due = trip.due;
        let bid = trip.bid().unwrap();
        assert_eq!(l.bots[0].spare(id), 10);
        let mut closed = l.bots[1].extra_stats.remove("craftShop").unwrap();
        let at = here(&l.bots[1]);
        let b = &mut l.bots[0];
        (b.loc_x, b.loc_y, b.loc_z) = at;
        assert!(
            l.supply_material(data(), Some(&store), 0, bid, due)
                .is_err()
        );
        closed["open"] = json!(true);
        l.bots[1].extra_stats.insert("craftShop".into(), closed);
        l.visit_suppliers(data(), Some(&store), due);
        assert_eq!(l.work.bid_trades, 1);
        assert!(l.work.bid_paid > 0);
        assert_eq!(l.bots[0].spare(id) + l.bots[1].spare(id), 10 + original);
        assert!(l.bots[1].spare(id) > original);
        assert_eq!(l.bots[0].adena - wallet, funds - l.bots[1].adena);
        assert_eq!(l.atomic_rows.len(), 2);
    }

    #[test]
    fn public_order_uses_the_quoted_line_after_walking_and_rejects_replay() {
        let (_dir, store, mut l, cfg, q) = workshop();
        let b = &mut l.bots[1];
        b.activity = "merchant".into();
        b.merchant_title = Some("Public".into());
        b.extra_stats.remove("craftShop");
        b.extra_stats.remove("gnomeStock");
        b.bag = Bag::default();
        let seller = b.id;
        let buyer = l.bots[0].id;
        let money = l.bots[0].adena;
        let before = l.bots[1].adena;
        let mut db = store.lock().unwrap();
        db.upsert_bot_life_states(&l.snapshot_rows(&l.bots, 1500))
            .unwrap();
        let lines = [1466, 1463]
            .into_iter()
            .map(|id| NewAfkTradeLineSpec {
                self_id: id,
                name: data().item_wire[&id].name.clone(),
                count: 6000,
                price: 5,
                enchant: 0,
                slot: 0,
                stackable: true,
            })
            .collect();
        let shop = db
            .open_bot_afk_trade_shop(
                &NewAfkTradeShopSpec {
                    owner_id: seller,
                    store_type: 1,
                    title: "Public".to_string(),
                    town: "Giran".to_string(),
                    loc_x: q.at.0,
                    loc_y: q.at.1,
                    loc_z: q.at.2,
                    head: 0,
                    package_sale: false,
                    escrow_adena: 0,
                    owner_adena_snapshot: None,
                    lines,
                },
                1500,
            )
            .unwrap()
            .shop;
        drop(db);
        l.bots[1].afk_shop = Some(AfkBotShop {
            city: None,
            shop_id: shop.id,
            store_type: 1,
            title: shop.title,
            package_sale: false,
            escrow_adena: 0,
            revision: shop.revision,
            lines: shop.lines,
        });
        l.tick_market(data(), &cfg, &store, 1700);
        assert_eq!(l.bots[0].adena, money);
        l.visit_suppliers(data(), Some(&store), 2000);
        let trip = l.bots[0].errand.as_ref().unwrap();
        let due = trip.due;
        let order = trip.order().unwrap();
        assert_eq!(order.id, 1463);
        assert!(order.counter.is_some());
        assert!(l.trade_at_counter(data(), &store, 0, order, 2001).is_none());
        assert_eq!(l.bots[0].spare(1463), 0);
        l.visit_suppliers(data(), Some(&store), due);
        assert_eq!(l.bots[0].spare(1463), 3000);
        assert_eq!(l.bots[0].adena, money - 15000);
        assert_eq!(l.bots[1].adena, before + 15000);
        assert!(
            l.trade_at_counter(data(), &store, 0, order, due + 1)
                .is_none()
        );
        let db = store.lock().unwrap();
        let shops = db.load_active_afk_trade_shops().unwrap();
        let left = |id| {
            shops[0]
                .lines
                .iter()
                .find(|line| line.self_id == id)
                .unwrap()
                .count
        };
        assert_eq!((left(1463), left(1466)), (3000, 6000));
        assert_eq!(
            db.load_items(buyer)
                .unwrap()
                .iter()
                .filter(|r| r.self_id == 1463)
                .map(|r| r.amount)
                .sum::<i64>(),
            3000
        );
    }

    #[test]
    fn storage_rebalances_once_without_selling_or_duplicating_after_restart() {
        let (_dir, store, mut l, cfg, q) = workshop();
        let id = q.id;
        let owner = l.bots[1].id;
        let initial = l.bots[1].spare(id);
        let fee = crate::persistence::WAREHOUSE_DEPOSIT_FEE_PER_SLOT;
        assert!(initial >= 6000);
        let wallet = l.bots[1].adena;
        // A low-demand grade shrinks the counter, not the supplier's debt.
        l.bots[0].profile.as_mut().unwrap().ammo.rank = "none";
        l.refresh_workshops(data(), &cfg, 2000);
        let seller = &l.bots[1];
        assert_eq!(seller.spare(id), 3000);
        assert_eq!(seller.adena, wallet - fee);
        assert_eq!(l.work.consignment_paid, 0);
        assert_eq!(seller.extra_stats["gnomeStock"]["1463"]["owed"], initial);
        assert_eq!(
            seller.warehouse.as_ref().unwrap().stacks[&id],
            initial - 3000
        );
        let rows = l.snapshot_rows(&l.bots, 2000);
        // Force a debit failure after recording the warehouse movement.
        l.bots[1].bag.edits.push(AddItemSpec {
            name: String::new(),
            self_id: 999999,
            amount: -1,
            stackable: true,
            slot: 0,
            enchant: 0,
        });
        assert!(
            l.commit_snapshot(&mut store.lock().unwrap(), &rows, &[])
                .is_err()
        );
        assert!(
            store
                .lock()
                .unwrap()
                .fetch_character_warehouse_items(owner)
                .unwrap()
                .is_empty()
        );
        l.bots[1].bag.edits.pop();
        l.commit_snapshot(&mut store.lock().unwrap(), &rows, &[])
            .unwrap();
        let mut restored = LivingWorld::default();
        restored.initialize(data(), &cfg, &store, 2001);
        let slot = restored.by_id[&owner];
        let seller = &restored.bots[slot];
        assert_eq!(seller.spare(id), 3000);
        assert_eq!(
            seller.warehouse.as_ref().unwrap().stacks[&id],
            initial - 3000
        );
        let buyer = restored.by_id[&l.bots[0].id];
        restored.bots[buyer].profile.as_mut().unwrap().ammo.rank = "d";
        restored.bots[buyer].activity = "hunting".into();
        restored.refresh_workshops(data(), &cfg, 3000);
        let seller = &restored.bots[slot];
        assert_eq!(seller.spare(id), initial);
        assert_eq!(restored.work.retrieved_shots, (initial - 3000) as u64);
        assert_eq!(restored.work.consignment_paid, 0);
        assert_eq!(seller.adena, wallet - fee);
        restored.save_on_close(data(), &store, 4000);
        let db = store.lock().unwrap();
        assert!(
            db.fetch_character_warehouse_items(owner)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            db.load_items(owner)
                .unwrap()
                .iter()
                .filter(|i| i.self_id == id)
                .map(|i| i.amount)
                .sum::<i64>(),
            initial
        );
    }

    #[test]
    fn warehouse_receipt_rebases_a_refill_during_an_inflight_deposit() {
        let (_dir, store, mut l, cfg, q) = workshop();
        let owner = l.bots[1].id;
        let total = l.bots[1].spare(q.id);
        l.start_worker_threads(&cfg, &store);
        l.bots[0].profile.as_mut().unwrap().ammo.rank = "none";
        l.refresh_workshops(data(), &cfg, 2000);
        l.next_persist_ms = 0;
        l.persist_cursor = 1; // This rolling slice contains the seller.
        {
            let _lock = store.lock().unwrap();
            assert!(l.schedule_checkpoint(&store, 2010));
            l.bots[0].profile.as_mut().unwrap().ammo.rank = "d";
            l.refresh_workshops(data(), &cfg, 2020);
            assert_eq!(l.bots[1].spare(q.id), total);
        }
        l.finish_checkpoint(true);
        assert_eq!(l.bots[1].spare(q.id), total);
        assert!(!l.bots[1].bag.is_empty());
        let rows = l.snapshot_rows(&l.bots, 2030);
        let mut db = store.lock().unwrap();
        assert_eq!(db.fetch_character_warehouse_items(owner).unwrap().len(), 1);
        l.commit_snapshot(&mut db, &rows, &[]).unwrap();
        assert!(l.bots[1].bag.is_empty());
        assert!(
            db.fetch_character_warehouse_items(owner)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            db.load_items(owner)
                .unwrap()
                .iter()
                .filter(|i| i.self_id == q.id)
                .map(|i| i.amount)
                .sum::<i64>(),
            total
        );
    }

    #[test]
    fn travelers_regenerate_once_within_a_living_world_tick() {
        let (_guard, store, mut l, _) = new_hunter();
        let mut cfg = SimulationConfig::default();
        cfg.bot_population.enabled = true;
        cfg.bot_population.max_bots = 1;
        l.initialized = true;
        l.wave = None;
        l.bots[0].mp = 2.;
        l.service_hunters(data(), 2000);
        let regen = l.bots[0].profile.as_ref().unwrap().mp_regen;
        assert!(l.bots[0].errand.as_ref().unwrap().due > 3000);
        for step in 1..=10 {
            l.tick(data(), &cfg, &store, 2000 + step * 100, &[]);
        }
        assert!(
            (l.bots[0].mp - 2. - regen * l2_stat_core::regen_state_multiplier(false, true)).abs()
                < 0.001
        );
    }

    fn geared_dealer() -> (
        TempDirGuard,
        Arc<Mutex<WorldStore>>,
        LivingWorld,
        SimulationConfig,
    ) {
        let (_dir, store, mut living, cfg, _) = workshop();
        let mut rates = RateProfile::default();
        rates.drop = 50.;
        living.suppliers = Suppliers::for_rates(data(), &rates);
        let seller = &mut living.bots[1];
        seller.extra_stats.remove("craftShop");
        seller
            .extra_stats
            .insert("stationTrader".into(), json!({"slot":0,"town":"Giran"}));
        seller.activity = "merchant".into();
        seller.class_id = 53;
        seller.level = 19;
        seller.extra_stats.remove("gnomeAllowance");
        let buyer = &mut living.bots[0];
        buyer.adena = 99_000_000;
        // Ask only the supplier market and keep its real gear, gate and fees.
        buyer.current_region.clear();
        living.refresh_workshops(data(), &cfg, 2000);
        let received = living.work.consigned_gear;
        assert!(received > 0);
        assert!(living.suppliers.workshops.offers(1463).is_empty());
        let b = &living.bots[0];
        // The C archer cannot wear any of the B/A offers. A knight
        // still wearing his C kit can trade up after crossing level 52.
        assert!(gear::upgrade(data(), &living.suppliers, b, None).is_none());
        let mut knight = make_bot_with_class(
            data(),
            &[],
            &store,
            202,
            "human",
            202,
            Some(43),
            1000,
            78,
            Some(5),
            None,
            None,
        )
        .unwrap();
        knight.level = 55;
        knight.adena = 99_000_000;
        knight.current_region.clear();
        (knight.loc_x, knight.loc_y, knight.loc_z) = here(b);
        living.by_id.remove(&b.id);
        living.by_id.insert(knight.id, 0);
        living.bots[0] = knight;
        (_dir, store, living, cfg)
    }

    #[test]
    fn dealer_escrows_only_committed_inventory_and_pays_once_after_sale() {
        let (_dir, store, mut living, cfg) = geared_dealer();
        let w = data();
        let b = &living.bots[0];
        let q = gear::upgrade(w, &living.suppliers, b, None).unwrap();
        let seller = living.bots[1].id;
        let key = q.id.to_string();
        let cost = living.bots[1].extra_stats["gnomeStock"][&key]["cost"]
            .as_i64()
            .unwrap();
        let before = living.bots[1].adena;
        living.publish_dealers(w, &store, 2100);
        assert!(living.bots[1].afk_shop.is_none());
        // The rolling checkpoint covers one bot per slice in this fixture.
        assert!(living.schedule_checkpoint(&store, 2200));
        assert!(living.schedule_checkpoint(&store, 2201));
        living.publish_dealers(w, &store, 2300);
        let s = living.bots[1].afk_shop.as_ref().expect("gear on the board");
        let line = s.lines.iter().find(|l| l.self_id == q.id).unwrap();
        assert_eq!((line.count, line.price), (1, q.price));
        assert!(line.source_object_id.is_some());
        assert_eq!(living.bots[1].spare(q.id), 0);
        assert!(
            !store
                .lock()
                .unwrap()
                .load_items(seller)
                .unwrap()
                .iter()
                .any(|i| i.id == line.source_object_id.unwrap())
        );
        living.refresh_workshops(w, &cfg, 2400);
        assert_eq!(living.bots[1].adena, before);
        assert_eq!(living.work.consignment_paid, 0);
        assert!(living.suppliers.workshops.offers(q.id).is_empty());
        living.rebuild_counters(w, &store, 2410);
        let q = gear::upgrade(w, &living.suppliers, &living.bots[0], None).unwrap();
        let order = q.order().unwrap();
        assert!(order.counter.is_some());
        let buyer = &mut living.bots[0];
        buyer.activity = "traveling".into();
        (buyer.loc_x, buyer.loc_y, buyer.loc_z) = q.at;
        assert_eq!(living.trade_at_counter(w, &store, 0, order, 2500), Some(1));
        assert_eq!(living.trade_at_counter(w, &store, 0, order, 2501), None);
        assert_eq!(living.bots[0].spare(q.id), 1);
        assert_eq!(living.bots[1].activity, "merchant");
        assert_eq!(living.bots[1].adena, before + q.price);
        for now in [2600, 2700] {
            living.refresh_workshops(w, &cfg, now);
            assert_eq!(living.bots[1].adena, before + q.price - cost);
            assert_eq!(living.work.consignment_paid, cost as u64);
        }
        // The next allowance round can append a new piece without
        // consuming other active lines or duplicating the buyer's item.
        let future = 2700 + 6 * 3600_000;
        let retained: Vec<_> = living.bots[1]
            .afk_shop
            .iter()
            .flat_map(|s| s.lines.iter())
            .filter(|l| l.count > 0)
            .map(|l| l.id)
            .collect();
        living.refresh_workshops(w, &cfg, future);
        assert!(living.schedule_checkpoint(&store, future));
        assert!(living.schedule_checkpoint(&store, future + 1));
        living.publish_dealers(w, &store, future + 100);
        let db = store.lock().unwrap();
        let shops = db.load_active_afk_trade_shops().unwrap();
        assert_eq!(shops.len(), 1);
        assert!(
            retained
                .iter()
                .all(|id| shops[0].lines.iter().any(|l| l.id == *id))
        );
        assert!(shops[0].lines.len() > retained.len());
        assert_eq!(
            db.load_items(living.bots[0].id)
                .unwrap()
                .iter()
                .filter(|i| i.self_id == q.id && !i.equipped)
                .count(),
            1
        );
        assert!(!db.load_items(seller).unwrap().iter().any(|i| {
            shops[0]
                .lines
                .iter()
                .any(|l| l.source_object_id == Some(i.id))
        }));
    }

    #[test]
    fn dealer_delivers_one_durable_piece_and_rechecks_budget_at_the_counter() {
        let (_dir, store, mut living, _cfg) = geared_dealer();
        let b = &living.bots[0];
        let q = gear::upgrade(data(), &living.suppliers, b, None).expect("useful traded equipment");
        assert_eq!(q.supplier, Some(living.bots[1].id));
        assert_eq!(q.available, 1);
        assert!(!data().item_wire[&q.id].stackable);
        let Seller::Workshop(order) = q.seller() else {
            panic!()
        };
        let cost = living.bots[1].extra_stats["gnomeStock"][q.id.to_string()]["cost"]
            .as_i64()
            .unwrap();
        let stock = living.bots[1].spare(q.id);
        let before = living.bots[1].adena;
        let buyer = &mut living.bots[0];
        buyer.activity = "traveling".into();
        (buyer.loc_x, buyer.loc_y, buyer.loc_z) = q.at;
        buyer.adena = q.price - 1;
        assert!(living.buy_from_workshop(data(), 0, order, 2100).is_none());
        assert_eq!(living.bots[1].spare(q.id), stock);
        living.bots[0].adena = 99_000_000;
        assert_eq!(living.buy_from_workshop(data(), 0, order, 2200), Some(1));
        assert!(living.buy_from_workshop(data(), 0, order, 2300).is_none());
        assert_eq!(living.bots[1].spare(q.id), stock - 1);
        assert_eq!(living.bots[1].adena, before + q.price - cost);
        assert_eq!(living.bots[0].adena, 99_000_000 - q.price);
        assert_eq!(living.work.workshop_gear_trades, 1);
        living.next_persist_ms = i64::MAX;
        assert!(living.schedule_checkpoint(&store, 2400));
        let db = store.lock().unwrap();
        let bag = db.load_items(living.bots[0].id).unwrap();
        let ids: Vec<_> = bag
            .iter()
            .filter(|it| it.self_id == q.id && !it.equipped)
            .collect();
        assert_eq!(ids.len(), 1);
        assert_eq!(ids[0].amount, 1);
        assert_eq!(ids[0].enchant, 0);
        assert_eq!(ids[0].slot, data().item_wire[&q.id].slot as i32);
    }

    #[test]
    fn fractional_supply_persists_per_grade_and_is_not_a_free_restock() {
        let (_dir, _store, mut l, cfg, _) = workshop();
        let actor = &mut l.bots[1];
        actor.extra_stats.remove("craftShop");
        actor
            .extra_stats
            .insert("stationTrader".into(), json!({"slot":0}));
        actor.activity = "merchant".into();
        actor.extra_stats.remove("gnomeAllowance");
        let now = 5000;
        l.refresh_workshops(data(), &cfg, now);
        let saved = l.bots[1].extra_stats["gnomeAllowance"].clone();
        assert!(saved.as_object().is_some_and(|p| !p.is_empty()));
        assert_eq!(l.work.consigned_gear, 0);
        l.refresh_workshops(data(), &cfg, now);
        assert_eq!(l.bots[1].extra_stats["gnomeAllowance"], saved);
        l.refresh_workshops(data(), &cfg, now + 20 * 3600_000);
        assert!(l.work.consigned_gear > 0);
        let total = l.work.consigned_gear;
        l.refresh_workshops(data(), &cfg, now + 20 * 3600_000);
        assert_eq!(l.work.consigned_gear, total);
    }

    #[test]
    fn a_workshop_quote_cannot_charge_remotely_or_after_closure() {
        let (_dir, _store, mut w, _cfg, q) = workshop();
        w.service_hunters(data(), 2000);
        let trip = w.bots[0].errand.as_ref().unwrap();
        let Some(Seller::Workshop(order)) = trip.seller else {
            panic!()
        };
        let due = trip.due;
        assert!(w.buy_from_workshop(data(), 0, order, 2001).is_none());
        w.bots[1].dead = true;
        let before = w.bots[1].spare(q.id);
        w.service_hunters(data(), due);
        assert_eq!(w.bots[0].adena, 500_000);
        assert_eq!(w.bots[0].spare(q.id), 0);
        assert_eq!(w.bots[1].spare(q.id), before);
        assert!(w.atomic_rows.is_empty());
        assert_eq!(w.work.workshop_misses, 1);
    }

    #[test]
    fn roll_back_both_sides_and_keep_a_second_deal_during_async_commit() {
        let (_dir, store, mut w, cfg, q) = workshop();
        let Seller::Workshop(order) = q.seller() else {
            panic!()
        };
        let b = &mut w.bots[0];
        b.activity = "traveling".into();
        (b.loc_x, b.loc_y, b.loc_z) = q.at;
        b.adena = q.price * 250;
        w.start_worker_threads(&cfg, &store);
        w.next_persist_ms = i64::MAX;
        assert_eq!(w.buy_from_workshop(data(), 0, order, 2000), Some(250));
        w.bots[1].bag.edits.push(AddItemSpec {
            self_id: 999999,
            amount: -1,
            stackable: true,
            enchant: 0,
            slot: 0,
            name: String::new(),
        });
        assert!(w.schedule_checkpoint(&store, 2010));
        w.finish_checkpoint(true);
        assert_eq!(w.work.checkpoint_failures, 1);
        assert_eq!(w.atomic_rows.len(), 2);
        let db_amount = || {
            store
                .lock()
                .unwrap()
                .load_items(w.bots[0].id)
                .unwrap()
                .into_iter()
                .filter(|i| i.self_id == q.id)
                .map(|i| i.amount)
                .sum::<i64>()
        };
        assert_eq!(db_amount(), 0);
        w.bots[1].bag.edits.pop();
        {
            let _lock = store.lock().unwrap();
            assert!(w.schedule_checkpoint(&store, 2020));
            w.bots[0].adena = q.price * 60;
            assert_eq!(w.buy_from_workshop(data(), 0, order, 2030), Some(60));
        }
        w.finish_checkpoint(true);
        assert_eq!(w.bots[0].spare(q.id), 310);
        assert_eq!(w.atomic_rows.len(), 2);
        assert!(w.schedule_checkpoint(&store, 2100));
        w.finish_checkpoint(true);
        assert!(w.atomic_rows.is_empty());
        let count: i64 = store
            .lock()
            .unwrap()
            .load_items(w.bots[0].id)
            .unwrap()
            .into_iter()
            .filter(|i| i.self_id == q.id)
            .map(|i| i.amount)
            .sum();
        assert_eq!(count, 310);
    }

    #[test]
    fn reindex_in_transit_demand_without_locking_or_selling_items() {
        let (_dir, _store, mut w, cfg, q) = workshop();
        let held = w.bots[1].spare(q.id);
        w.service_hunters(data(), 2000);
        let order = w.bots[0].errand.as_ref().unwrap().order().unwrap();
        assert_eq!(order.units, Some(3000));
        for at in [3000, 8000, 13000] {
            w.refresh_workshops(data(), &cfg, at);
            assert!(
                w.suppliers
                    .workshops
                    .find(&w.bots[0], q.id, held - 2999)
                    .is_none()
            );
            let quote = w
                .suppliers
                .workshops
                .find(&w.bots[0], q.id, held - 3000)
                .unwrap();
            assert_eq!(quote.available, held - 3000);
            assert_eq!(w.bots[1].spare(q.id), held);
        }
        w.bots[0].errand = None;
        w.refresh_workshops(data(), &cfg, 18000);
        assert!(w.suppliers.workshops.find(&w.bots[0], q.id, held).is_some());
        assert_eq!(w.work.workshop_trades, 0);
    }
}
