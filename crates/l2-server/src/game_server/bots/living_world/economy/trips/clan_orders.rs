//! Saved C4 errands. A ticket refers to a revision and an exact seller,
//! never to a free item or an entitlement to spend the member's money.
use super::*;
use crate::game_server::bots::living_world::clans::tasks::craft::draw;
use crate::persistence::bot_clans::tasks::Order;

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct Ticket {
    clan: i64,
    order: i64,
    revision: i64,
    item: u32,
    kind: Work,
}
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
enum Work {
    Market(Listing),
    Craft { smith: i64, recipe: i32 },
}
impl Ticket {
    pub(super) fn purpose(self) -> &'static str {
        match self.kind {
            Work::Market(_) => "Clan purchase",
            Work::Craft { .. } => "Clan crafting",
        }
    }
    pub(super) fn item(self) -> u32 {
        self.item
    }
    fn matches(self, o: &Order) -> bool {
        self.order == o.id && self.clan == o.clan_id && self.revision == o.revision
    }
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn wait_for_order(&mut self, now: i64) -> bool {
        let busy = self.kill_progress > 0. || self.hunt.as_ref().is_some_and(|h| h.engaged());
        self.order_wait_until_ms = if busy && self.party_id.is_none() {
            now.saturating_add(30_000)
        } else {
            0
        };
        busy
    }

    pub(in crate::game_server::bots::living_world) fn on_order_trip(&self, o: &Order) -> bool {
        matches!(self.errand.as_deref().and_then(|e|e.seller),Some(Seller::Assignment{assignment}) if assignment.matches(o))
    }
    pub(in crate::game_server::bots::living_world) fn stop_order_trip(
        &mut self,
        o: &Order,
        now: i64,
    ) -> bool {
        if !self.on_order_trip(o) {
            return false;
        }
        self.errand = None;
        if !self.dead {
            leave_shop(self, now);
        }
        true
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn visit_order_counter(
        &mut self,
        idx: usize,
        o: &Order,
        listing: Listing,
        now: i64,
    ) -> bool {
        self.send_for_order(idx, o, listing.at, Work::Market(listing), now)
    }

    pub(in crate::game_server::bots::living_world) fn visit_order_smith(
        &mut self,
        idx: usize,
        smith: usize,
        o: &Order,
        recipe: i32,
        now: i64,
    ) -> bool {
        let provider = &self.bots[smith];
        if provider.phase != "cold"
            || provider.dead
            || provider.errand.is_some()
            || provider.activity == "traveling"
            || provider.clan_duty()
        {
            return false;
        }
        let at = here(provider);
        self.send_for_order(
            idx,
            o,
            at,
            Work::Craft {
                smith: provider.id,
                recipe,
            },
            now,
        )
    }

    pub(in crate::game_server::bots::living_world) fn order_traveler(
        &self,
        idx: usize,
        o: &Order,
    ) -> bool {
        let b = &self.bots[idx];
        if b.phase != "cold"
            || b.clan_id != o.clan_id
            || !o.settings.assigned(b.id)
            || b.party_id.is_some()
            || b.dead
            || b.clan_duty()
            || b.errand.is_some()
            || b.courier.is_some()
            || b.observing_raid.is_some()
            || b.on_ambition()
            || !matches!(b.activity.as_str(), "hunting" | "resting")
            || b.karma > 0
            || self.is_trading(b.id)
            || !self.owns_balances(b)
        {
            return false;
        }
        true
    }
    fn send_for_order(&mut self, idx: usize, o: &Order, at: Point, kind: Work, now: i64) -> bool {
        if !self.order_traveler(idx, o) || self.bots[idx].wait_for_order(now) {
            return false;
        }
        let b = &self.bots[idx];
        let Some(route) = Route::town(b, here(b), at, false) else {
            return false;
        };
        if route.fee() > self.suppliers.order_budget(b).unwrap_or_default() {
            return false;
        }
        let assignment = Ticket {
            clan: o.clan_id,
            order: o.id,
            revision: o.revision,
            item: o.settings.item_id,
            kind,
        };
        // The fare and route belong to this single life row. A linked
        // multi-actor snapshot would bar the buyer from paying on arrival.
        if !depart(
            &mut self.bots[idx],
            at,
            Some(Seller::Assignment { assignment }),
            route,
            now,
        ) {
            return false;
        }
        self.work.clan_order_trips += 1;
        self.trace.record(self.bots[idx].id, "errand", || json!({"phase":"taken","item":assignment.item,
            "errandKey":assignment.order.to_string(),"revision":assignment.revision}));
        true
    }

    fn accept_order_trip(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        index: usize,
        t: Ticket,
        now: i64,
    ) -> std::io::Result<bool> {
        let Some(owner) = db.order_owner(t.clan)? else {
            return Ok(false);
        };
        let Some(o) = db
            .current_order(t.clan)?
            .filter(|o| t.matches(o) && o.status == "active")
        else {
            return Ok(false);
        };
        let b = &self.bots[index];
        if b.clan_id != t.clan
            || b.phase != "cold"
            || !o.settings.assigned(b.id)
            || self.is_trading(b.id)
            || b.party_id.is_some()
            || b.dead
            || b.clan_duty()
            || !self.owns_balances(b)
        {
            return Ok(false);
        }
        match t.kind {
            Work::Market(q) => self.settle_order_listing(w, db, owner, &o, index, q, now),
            Work::Craft { smith, recipe } => {
                let p = &o.plan["craft"];
                if p["customerId"] != b.id
                    || p["providerId"] != smith
                    || p["nextRecipeId"] != recipe
                {
                    return Ok(false);
                }
                self.make_order_batch(w, db, owner, &o, now, draw(&o, now))
            }
        }
    }
}

/// Retain the saved itinerary while the checkpoint owns the writer.
pub(super) fn arrive(
    l: &mut LivingWorld,
    w: &LoadedWorldData,
    store: Option<&Mutex<WorldStore>>,
    index: usize,
    t: Ticket,
    now: i64,
) -> bool {
    let Some(store) = store else {
        l.bots[index].errand = None;
        return true;
    };
    let Ok(mut db) = store.try_lock() else {
        return false;
    };
    if !l.inventory_ready() {
        return false;
    }
    l.bots[index].errand = None;
    let result = l.accept_order_trip(w, &mut db, index, t, now);
    l.trace.record(l.bots[index].id, "errand", || json!({"phase":if matches!(result,Ok(true)) {"done"}else{"failed"},
        "item":t.item,"errandKey":t.order.to_string(),"revision":t.revision}));
    match result {
        Ok(true) => l.wake_order(t.clan),
        Ok(false) => l.work.clan_order_misses += 1,
        Err(e) => {
            l.work.clan_order_misses += 1;
            l.finance_failure(t.clan, &e);
        }
    }
    true
}
