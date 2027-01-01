//! One bounded lane for manual clan work. Idle worlds keep no per-bot
//! orders and only probe the partial index for open orders on refresh.
use super::*;
use crate::game_server::bots::chatter::adventurer;
use crate::persistence::bot_clans::tasks::{Change, Order};
use l2_clan_core::player_orders::{Route, Settings, Strategy};
use serde_json::{Value, json};
pub(in crate::game_server::bots::living_world) mod craft;
mod farm;
mod market;
mod planning;
mod requests;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Board {
    next_scan: i64,
    active: VecDeque<i64>,
    // Keep the manual ownership set beyond the turn that reviewed a clan.
    // An unknown list at boot or after a read error cannot authorize a trip.
    manual: Option<HashSet<i64>>,
    enabled: bool,
    patterns: craft::Patterns,
}
impl Board {
    fn wake(&mut self, clan: i64) {
        if let Some(manual) = &mut self.manual {
            manual.insert(clan);
        }
        if !self.active.contains(&clan) {
            self.active.push_back(clan);
        }
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn equipment_hunt_limits(
        &self,
        c: &SimClan,
    ) -> Option<(usize, usize, i32)> {
        let board = &self.finance.tasks;
        if !board.enabled
            || board.manual.as_ref()?.contains(&c.id)
            || !c.at_war_with.is_empty()
            || !self.by_id.contains_key(&c.leader_id)
        {
            return None;
        }
        // Only a current equipment or raid-preparation strategy can
        // promote an early clan. Keep level trials and orders in charge.
        let strategy = self.strategies.current(c.id);
        if let Some(s) = strategy {
            if !matches!(
                s["objective"].as_str(),
                Some("equip_roster" | "raid_preparation")
            ) {
                return None;
            }
        } else if c.level < 3 {
            return None;
        }
        self.field_limits(c.id)
    }

    pub(in crate::game_server::bots::living_world) fn index_order_sources(
        &mut self,
        w: &LoadedWorldData,
        rates: RateProfile,
    ) {
        self.sources = grounds::sources::Sites::build(w, &self.spots, rates);
        self.finance.tasks.patterns = craft::Patterns::build(w);
    }
    pub(in crate::game_server::bots::living_world) fn wake_order(&mut self, clan: i64) {
        self.finance.tasks.wake(clan);
    }
    pub(in crate::game_server::bots::living_world) fn process_orders(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        config: &SimulationConfig,
        now: i64,
    ) {
        self.finance.tasks.enabled =
            config.clan_simulation.enabled && config.bot_population.background_party_enabled;
        if self.receipt.is_some() {
            return;
        }
        self.configure_fields(config);
        if let Some(job) = config.observer.as_ref().and_then(|o| o.orders.take()) {
            let clan = job.request.clan;
            let result = self
                .handle_order(w, db, job.request, now)
                .unwrap_or_else(|e| {
                    self.finance_failure(clan, &e);
                    json!({"ok":false,"code":"clan_order_busy"})
                });
            let _ = job.reply.send(result);
        } else {
            let board = &mut self.finance.tasks;
            if board.active.is_empty() && now >= board.next_scan {
                board.next_scan = now.saturating_add(5000);
                match db.order_clans() {
                    Ok(clans) => {
                        board.manual = Some(clans.iter().copied().collect());
                        board.active = clans.into();
                    }
                    Err(e) => {
                        board.manual = None;
                        self.finance_failure(0, &e);
                        return;
                    }
                }
            }
            let Some(clan) = board.active.pop_front() else {
                return;
            };
            if let Err(e) = self.review_order(w, db, clan, now) {
                self.finance_failure(clan, &e);
            }
        }
    }

    fn recall_order(&mut self, o: &Order, roster: &[i64], now: i64) {
        self.recall_field(o.clan_id, now);
        for &id in roster {
            if let Some(&i) = self.by_id.get(&id) {
                self.bots[i].order_wait_until_ms = 0;
                self.bots[i].stop_order_trip(o, now);
            }
        }
    }

    fn review_order(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        clan: i64,
        now: i64,
    ) -> io::Result<()> {
        let Some(prev) = db.current_order(clan)?.filter(|o| !o.paused()) else {
            self.recall_field(clan, now);
            return Ok(());
        };
        let Some(owner) = db.order_owner(clan)? else {
            self.recall_field(clan, now);
            return Ok(());
        };
        self.review_field(w, db, owner, &prev, now)?;
        self.work.clan_order_reviews += 1;
        let roster = db.task_members(clan)?;
        let delivered = self.deliver_order(w, db, owner, &prev, &roster, now)?;
        // A buyer is unavailable to the planner precisely while acting on
        // this quote. Avoid replacing an active itinerary on every poll.
        let en_route = roster.iter().any(|id| {
            self.by_id
                .get(id)
                .is_some_and(|&i| self.bots[i].on_order_trip(&prev))
        });
        if en_route {
            if !delivered
                && db
                    .order_holdings(&prev, prev.plan["delivery"]["kind"] == "best_upgrade")?
                    .amount
                    == prev.plan["delivery"]["warehouseAmount"]
                        .as_i64()
                        .unwrap_or(0)
            {
                return Ok(());
            }
            self.recall_order(&prev, &roster, now);
        }
        let mut o = prev.clone();
        let mut goal = self.evaluate_order(w, db, &mut o, &roster, Change::Refresh, now)?;
        if o.status != prev.status || o.plan != prev.plan || o.reason_code != prev.reason_code {
            db.save_order(owner, Some(&prev), &mut o, &mut goal, Change::Refresh, now)?;
        }
        self.assign_field(db, owner, &o, &roster, now)?;
        if !delivered
            && o.status == "active"
            && o.plan["kind"] == "market"
            && let Some((index, quote)) = self.order_buyer(&o, &roster, o.remaining())
        {
            self.visit_order_counter(index, &o, quote, now);
        }
        if !delivered
            && o.status == "active"
            && o.plan["kind"] == "craft"
            && self.make_order_batch(w, db, owner, &o, now, craft::draw(&o, now))?
        {
            // Re-read actual yield, including failed and multi-output crafts.
            let before = o.clone();
            let mut goal = self.evaluate_order(w, db, &mut o, &roster, Change::Refresh, now)?;
            if o.status != before.status || o.plan != before.plan {
                db.save_order(
                    owner,
                    Some(&before),
                    &mut o,
                    &mut goal,
                    Change::Refresh,
                    now,
                )?;
            }
        }
        Ok(())
    }
}
