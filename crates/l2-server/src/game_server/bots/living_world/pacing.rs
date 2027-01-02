//! Schedule already due fights between world updates on large populations.
//! A hunter keeps the five-second deadline and its own exact elapsed time.
//! Only whole parties are resolved. At normal speed the roster and field
//! reviews and the market get separate frames after their deadline.
//! Anchor periodic persistence to world updates, but copy rows in the
//! next free frame. Economic transactions and grants bypass that queue.
use super::*;
use crate::game_server::perf::elapsed_us;
use std::time::Instant;

const PERIOD: i64 = 250;
const MIN_POPULATION: usize = 4096;
const CASTS: i64 = 64;
const PARTY_PERIOD: i64 = 15_000;
const PARTY_SPREAD: i64 = 3_000;
// A 20k world needs up to 4k ordinary invitations per second. Leave
// headroom for interrupted casts and roster changes. The main update
// also owns movement and trade, so do most work in the other three.
const MAIN_HUNTERS: usize = 192;
const SLICE_HUNTERS: usize = 1_600;

// Select by absolute due time, then restore slot order for reproducible
// solo fights and RNG. A chosen hunter still brings the entire party.
// A skipped frame cannot lose an invitation or accrue a second reward.
fn take_oldest(due: &mut [usize], limit: usize, deadline: impl Fn(usize) -> i64) -> usize {
    if due.len() <= limit {
        return due.len();
    }
    due.select_nth_unstable_by_key(limit, |&i| (deadline(i), i));
    due[..limit].sort_unstable();
    limit
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
enum Review {
    #[default]
    Idle,
    Rosters,
    Fields,
}
impl Review {
    // A 4x world has fewer free frames between population updates.
    // Give a scheduled review a bounded opportunity to use one before
    // adding it to a full movement + economy update.
    fn can_wait(self, now: i64, next: i64, paced: bool, between: bool) -> bool {
        !between
            && paced
            && self != Self::Idle
            && (PARTY_PERIOD - PARTY_SPREAD + 1..=PARTY_PERIOD).contains(&next.saturating_sub(now))
    }

    // Keep the same cadence even when the server advances time in large steps.
    fn advance(&mut self, due: bool, paced: bool, between: bool) -> (bool, bool) {
        if between {
            return match *self {
                Self::Idle => (false, false),
                Self::Rosters => {
                    *self = Self::Fields;
                    (true, false)
                }
                Self::Fields => {
                    *self = Self::Idle;
                    (false, true)
                }
            };
        }
        let old = std::mem::take(self);
        if due && paced && old == Self::Idle {
            *self = Self::Rosters;
            return (false, false);
        }
        (due || old == Self::Rosters, due || old != Self::Idle)
    }
}

#[derive(Default)]
pub(super) struct Pacing {
    review: Review,
    market_pending: bool,
    // One supplier pass per population update, including the fallback
    // when every intervening frame was busy.
    supplied_at: Option<i64>,
    pub(super) checkpoint_at: Option<i64>,
    last: i64,
    carry: i64,
    // Appends preserve indices. We discard this short horizon on each main
    // tick, then recheck deadlines and live ownership at every dispatch.
    horizon: Option<(i64, usize)>,
    upcoming: Vec<usize>,
    changed: Vec<usize>,
}

impl Pacing {
    fn enabled(n: usize, scale: f64) -> bool {
        // Leave accelerated worlds which already advance at least this
        // much per real update on the original schedule.
        n >= MIN_POPULATION && scale <= 4.
    }

    // Anchor the schedule to world updates. Waiting for an idle frame or
    // an outstanding SQLite receipt must never shift the next 5s deadline.
    fn market(&mut self, deadline: &mut i64, now: i64, pace: bool) -> bool {
        let pending = std::mem::take(&mut self.market_pending);
        if now < *deadline {
            return pending;
        }
        *deadline = now.saturating_add(5000);
        self.market_pending = pace && !pending;
        !self.market_pending
    }

    fn supply_window(&self, base: i64, now: i64) -> bool {
        self.supplied_at.is_none() && base > 0 && (500..1000).contains(&now.saturating_sub(base))
    }

    fn supply(&mut self, now: i64, between: bool) -> bool {
        if between {
            if self.supplied_at.is_some() {
                return false;
            }
            self.supplied_at = Some(now);
            true
        } else {
            self.supplied_at
                .take()
                .is_none_or(|at| now.saturating_sub(at) >= 1000)
        }
    }

    fn due(&self, base: i64, now: i64) -> bool {
        let offset = now.saturating_sub(base);
        (PERIOD..1000).contains(&offset)
            && offset / PERIOD > self.last.saturating_sub(base).max(0) / PERIOD
    }

    // The support planner is budgeted per simulated second. More scheduling
    // opportunities must not multiply the number of new casts it can buy.
    fn budget(&mut self, now: i64, enabled: bool) -> usize {
        let elapsed = now.saturating_sub(self.last);
        let budget = if !enabled || self.last == 0 || !(0..1000).contains(&elapsed) {
            self.carry = 0;
            CASTS
        } else {
            self.carry += elapsed * CASTS;
            let grant = self.carry / 1000;
            self.carry %= 1000;
            grant
        };
        self.last = now;
        budget as usize
    }
}

pub(super) fn effects(
    bot: &mut BotState,
    world: &LoadedWorldData,
    now_ms: i64,
    by_id: &HashMap<i64, usize>,
    visibility: &mut BotVisibility,
    work: &mut BotWork,
) {
    if !bot.dead && bot.buffs.has_pulses() && !visibility.is_tracked(bot.id) {
        let combat = bot.activity == "pvp" || bot.hunt.as_ref().is_some_and(|h| h.engaged());
        let (hp, mp, credited) =
            bot.buffs
                .pulse_for(now_ms.max(0) as u64, bot.id, bot.hp, bot.max_hp, combat);
        for helper in credited {
            let player = !by_id.contains_key(&i64::from(helper));
            work.aid_memories +=
                u64::from(bot.remember(helper.into(), Interaction::Healed, player, now_ms));
        }
        bot.hp = (bot.hp + hp).min(bot.max_hp);
        bot.mp = (bot.mp + mp).clamp(0., bot.max_mp);
    }
    if bot.party_id.is_some() || bot.dead || bot.activity == "party_companion" {
        bot.buffs.declined = false;
    }
    let now = now_ms.max(0) as u64;
    // The visible actor applies its final tick to hot_world first.
    if !bot.dead && bot.buffs.pulse_due(now) && visibility.is_tracked(bot.id) {
        return;
    }
    if let Some(stats) = bot.buffs.expire_changes(now) {
        if stats {
            super::super::buffs::recompute_visible(bot, world, visibility);
        }
        work.buff_expiries += 1;
    }
}
impl LivingWorld {
    pub(super) fn review_parties(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        now: i64,
        between: bool,
    ) {
        let due = !between && now >= self.next_party_ms;
        if due {
            self.next_party_ms = now.saturating_add(PARTY_PERIOD);
        }
        let paced = Pacing::enabled(self.bots.len(), config.world_time_scale);
        if !due
            && self
                .pacing
                .review
                .can_wait(now, self.next_party_ms, paced, between)
        {
            return;
        }
        let (rosters, fields) = self.pacing.review.advance(due, paced, between);
        if rosters
            && config.bot_population.enabled
            && config.bot_population.background_party_enabled
        {
            let timer = Instant::now();
            let size = config.bot_population.party_max_size;
            let start = !self.admitting();
            if start {
                self.start_admission(world, size, now);
            }
            // Cleanup touches every roster. The first eligibility slice
            // can use the next free frame with the same candidate pool.
            let split = start && paced && between && self.admitting();
            let batch = if paced { 384 } else { usize::MAX };
            let finished = !split && self.admit_hunters(world, size, batch);
            self.work.peak_us.rosters = self.work.peak_us.rosters.max(elapsed_us(timer));
            if !finished {
                self.pacing.review = Review::Rosters;
                return;
            }
        }
        if fields && config.bot_population.background_resolver_enabled {
            let timer = Instant::now();
            self.balance_fields(now, false);
            self.work.peak_us.fields = self.work.peak_us.fields.max(elapsed_us(timer));
        }
    }

    // Reconcile a completed equipment receipt before the next market
    // or rolling save writes unrelated rows through the same connection.
    // The writer may still hold the mutex briefly after the acknowledgement.
    // Keeping the owner reserved until the next pass is safe in that case.
    fn before_dispatch(&mut self, world: &LoadedWorldData, store: &Mutex<WorldStore>) {
        self.finish_checkpoint(false);
        if !self.kit_reload.is_empty()
            && self.receipt.is_none()
            && let Ok(mut st) = store.try_lock()
        {
            let t = Instant::now();
            self.reload_committed_kits(world, &mut st);
            self.work.peak_us.kits = self.work.peak_us.kits.max(elapsed_us(t));
        }
    }

    pub(super) fn review_checkpoint(
        &mut self,
        world: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        now: i64,
        scale: f64,
    ) {
        self.before_dispatch(world, store);
        let paced = Pacing::enabled(self.bots.len(), scale) && self.persist_tx.is_some();
        self.poll_checkpoint(store, now, scale, paced, false);
    }

    // Only the due time crosses a frame boundary. Capture the current
    // balances, gear, quest progress and whole loot rosters at dispatch.
    // Collapse missed periods on stalls, and retry busy writers without
    // ever waiting on a store lock in an otherwise idle frame.
    fn poll_checkpoint(
        &mut self,
        store: &Mutex<WorldStore>,
        now: i64,
        scale: f64,
        paced: bool,
        between: bool,
    ) {
        let timer = Instant::now();
        self.settle_help();
        let due = now >= self.next_persist_ms;
        let pending = self.pacing.checkpoint_at.take();
        let park = due && paced && pending.is_none() && !between;
        if park {
            self.pacing.checkpoint_at = Some(now);
        }
        let rolling = !park && (due || pending.is_some());
        let urgent = self.receipt.is_none()
            && (!self.dirty_training.is_empty() || !self.atomic_rows.is_empty());
        if (rolling || urgent) && self.schedule_checkpoint(store, now) && rolling {
            let anchor = if between {
                self.work.checkpoint_slices += 1;
                pending.unwrap_or(now)
            } else {
                self.work.checkpoint_fallbacks += u64::from(pending.is_some());
                now
            };
            self.next_persist_ms = anchor.saturating_add(persist_step_ms(scale));
        } else if rolling && paced {
            self.pacing.checkpoint_at = Some(if between { pending.unwrap_or(now) } else { now });
        }
        let us = elapsed_us(timer);
        self.work.snapshot_us += us;
        self.work.peak_us.snapshot = self.work.peak_us.snapshot.max(us);
    }

    /// Pay and move only at the actual simulation clock, with the same
    /// inventory guards as a main update. A new material contract must
    /// still get its admission pass before another solo pull.
    pub(super) fn review_suppliers(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Mutex<WorldStore>,
        now: i64,
        between: bool,
    ) {
        self.material_mode(config.bot_population.background_party_enabled);
        if self.pacing.supply(now, between) {
            let timer = Instant::now();
            self.visit_suppliers(world, Some(store), now);
            self.work.peak_us.supplier_visits =
                self.work.peak_us.supplier_visits.max(elapsed_us(timer));
            if between {
                self.work.supply_frames += 1;
            } else if Pacing::enabled(self.bots.len(), config.world_time_scale) {
                self.work.supply_fallbacks += 1;
            }
        }
        if config.bot_population.background_party_enabled && self.material_index.pending() {
            self.assemble_materials(world, config.bot_population.party_max_size, now);
        }
    }

    pub(super) fn review_market(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now: i64,
    ) {
        // New worlds advertise their first shops immediately. A pending
        // review always falls back to the following update on a long frame.
        let pace = (self.work.updates > 1 || self.next_market_ms > self.started_ms)
            && Pacing::enabled(self.bots.len(), config.world_time_scale);
        if self.pacing.market(&mut self.next_market_ms, now, pace) {
            self.run_market(world, config, store, now);
        }
    }

    fn run_market(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now: i64,
    ) {
        let timer = Instant::now();
        self.tick_market(world, config, store, now);
        let us = elapsed_us(timer);
        self.work.market_us += us;
        self.work.peak_us.market = self.work.peak_us.market.max(us);
    }

    pub(in crate::game_server) fn between_updates(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        store: &Arc<Mutex<WorldStore>>,
        now: i64,
    ) -> u64 {
        if !self.initialized || !config.bot_population.enabled {
            return 0;
        }
        let paced = Pacing::enabled(self.bots.len(), config.world_time_scale);
        let fights_due = paced && self.pacing.due(self.last_tick_ms, now);
        if paced
            && !fights_due
            && now > self.last_tick_ms
            && (self.pacing.market_pending
                || (self.pacing.checkpoint_at.is_some() && self.persist_tx.is_some()))
        {
            let timer = Instant::now();
            self.before_dispatch(world, store);
            // Service the less frequent market first. A newly queued
            // checkpoint could leave it waiting on SQLite until next tick.
            if self.receipt.is_none() {
                if std::mem::take(&mut self.pacing.market_pending) {
                    self.run_market(world, config, store, now);
                } else {
                    self.poll_checkpoint(store, now, config.world_time_scale, true, true);
                }
                self.revision = self.revision.wrapping_add(1);
                return elapsed_us(timer);
            }
            if self.pacing.review == Review::Idle {
                return elapsed_us(timer);
            }
        }
        if paced && !fights_due && self.pacing.supply_window(self.last_tick_ms, now) {
            let timer = Instant::now();
            self.before_dispatch(world, store);
            // Inventory receipts first. A busy writer or a missed frame
            // leaves the main update responsible, without an extra pass.
            if self.receipt.is_none() {
                self.review_suppliers(world, config, store, now, true);
                let us = elapsed_us(timer);
                self.work.commerce_us += us;
                self.work.peak_us.commerce = self.work.peak_us.commerce.max(us);
                self.revision = self.revision.wrapping_add(1);
                return us;
            }
        }
        // Materialize queued characters in idle frames, even before the
        // population is large enough for the combat scheduler. Spawning
        // waves and evaluating capacity still belong to the main clock.
        if !self.pending_spawns.is_empty()
            && !fights_due
            && self.pacing.review == Review::Idle
            && !self.pacing.market_pending
            && now > self.last_tick_ms
        {
            let timer = Instant::now();
            let count = self.bots.len();
            self.seed_slice(world, store, now, config.effective_max_level(), 2, 2);
            if self.bots.len() != count {
                self.revision = self.revision.wrapping_add(1);
            }
            let us = elapsed_us(timer);
            self.work.peak_us.seed = self.work.peak_us.seed.max(us);
            return us;
        }
        if !paced {
            return 0;
        }
        if !fights_due {
            if self.pacing.review == Review::Idle {
                return 0;
            }
            // Do not stack these scans on top of a fight slice, the market,
            // the Observer snapshot and a scheduled population checkpoint.
            let timer = Instant::now();
            self.review_parties(world, config, now, true);
            let us = elapsed_us(timer);
            self.work.social_us += us;
            self.work.peak_us.social = self.work.peak_us.social.max(us);
            self.revision = self.revision.wrapping_add(1);
            return us;
        }
        let timer = Instant::now();
        self.finish_checkpoint(false);
        self.work.cold_slices += 1;
        self.resolve_hunts(world, config, now, true);
        if !self.pending_training.is_empty() {
            let train = Instant::now();
            self.reconcile_training(world, store, now, None);
            let us = elapsed_us(train);
            self.work.training_us += us;
            self.work.peak_us.training = self.work.peak_us.training.max(us);
        }
        elapsed_us(timer)
    }

    pub(super) fn resolve_hunts(
        &mut self,
        world: &LoadedWorldData,
        config: &SimulationConfig,
        now_ms: i64,
        between: bool,
    ) {
        let timer = Instant::now();
        // If there were no intermediate frames at all (e.g. coarse
        // simulation stepping), drain the whole queue on this update.
        let had_slices = self
            .pacing
            .horizon
            .is_none_or(|(base, _)| self.pacing.last > base);
        let allowance = self.pacing.budget(
            now_ms,
            Pacing::enabled(self.bots.len(), config.world_time_scale),
        );
        // Parallel cold resolution: only non-dead hunting bots whose resolve
        // timer is due. AFK merchants stand in town with an open store and must
        // not resolve cold kills (their stale or placeholder mob fields are not
        // a hunting spot).
        let rates = reward_rate_profile(&config.general);
        // The base pass already has the full roster in cache. Build the
        // one-second candidate list there instead of touching thousands of
        // inactive profiles three more times. Do not trust cached eligibility.
        let competing = crate::game_server::bots::cold_olympiad::active_and_hvb_match_participants(&self.cold_olympiad);
        let live = |b: &BotState| {
            if competing.contains(&b.id) { return false; }
            !b.dead
                && b.phase != "hot"
                && b.activity == "hunting"
                && !b.war_patrol()
                && (b.order_wait_until_ms <= now_ms
                    || b.kill_progress > 0.
                    || b.hunt.as_ref().is_some_and(|h| h.engaged()))
                && (b.observing_raid.is_none() || b.hunt.as_ref().is_some_and(|h| h.engaged()))
                && !is_seated_bot(b)
                && (!between || !self.bot_visibility.is_tracked(b.id))
        };
        let mut due_indices = Vec::new();
        let paced = Pacing::enabled(self.bots.len(), config.world_time_scale);
        let horizon = (self.last_tick_ms, self.bots.len());
        if between
            && paced
            && self.pacing.horizon == Some(horizon)
            && (0..1000).contains(&now_ms.saturating_sub(self.last_tick_ms))
        {
            for &i in &self.pacing.upcoming {
                let bot = &self.bots[i];
                if bot.next_resolve_ms <= now_ms && live(bot) {
                    due_indices.push(i)
                }
            }
        } else {
            let cache = !between && paced && self.last_tick_ms == now_ms;
            self.pacing.upcoming.clear();
            self.pacing.horizon = cache.then_some(horizon);
            let end = now_ms.saturating_add(1_000);
            for (i, bot) in self.bots.iter().enumerate() {
                if bot.next_resolve_ms <= now_ms {
                    if live(bot) {
                        due_indices.push(i)
                    }
                } else if cache && bot.next_resolve_ms < end {
                    self.pacing.upcoming.push(i)
                }
            }
        }
        if paced && (between || (had_slices && self.pacing.horizon.is_some())) {
            let limit = if between { SLICE_HUNTERS } else { MAIN_HUNTERS };
            let take = take_oldest(&mut due_indices, limit, |slot| {
                self.bots[slot].next_resolve_ms
            });
            if take < due_indices.len() {
                let deferred = (due_indices.len() - take) as u64;
                self.work.cold_deferred += deferred;
                self.work.peak_cold_queue = self.work.peak_cold_queue.max(deferred);
                if !between {
                    // The horizon already includes every candidate seen
                    // on intermediate frames. Append main-tick overflow
                    // just once. Recheck phase and party membership later.
                    self.pacing.upcoming.extend_from_slice(&due_indices[take..]);
                    self.pacing.upcoming.sort_unstable();
                }
                due_indices.truncate(take);
            }
        }
        // Check the recorded field only before a pull. Do not let a late
        // death or a roster change teleport an in-progress fight elsewhere.
        let mut regroup = Vec::new();
        let mut departed = false;
        for &slot in &due_indices {
            let b = &self.bots[slot];
            if b.kill_progress > 0.
                || b.clan_duty()
                || b.observing_raid.is_some()
                || b.hunt.as_ref().is_some_and(|m| m.engaged())
            {
                continue;
            }
            if b.party_id.is_some() {
                if self.avoids_with_party(b, &b.spot_id) {
                    regroup.push((slot, true));
                }
                continue;
            }
            if b.karma > 0 {
                continue;
            }
            // Do not start a new solo pull with an empty bow. Wake the
            // supplier pass and discard only idle time, never a live fight.
            if b.empty_quiver() && b.adena > 0 && !grounds::earning::commanded(b) {
                let bot = &mut self.bots[slot];
                bot.next_review_ms = now_ms;
                reset_bot_resolve_window(bot, now_ms);
                departed = true;
                continue;
            }
            if b.waiting_for_hunt() && !grounds::earning::commanded(b) {
                departed |= self.route_waiter(world, slot, now_ms);
            } else if b.must_leave_ground() {
                self.leave_ground(world, slot, now_ms);
                departed = true;
            } else if b.hunt.is_none()
                && b.mob_max_hp > 1.
                && !grounds::earning::commanded(b)
                && let Some(s) = self.hunt_index.safer(&self.spots, world, b)
            {
                economy::travel_to_field(&mut self.bots[slot], s, now_ms);
                departed = true;
            }
        }
        if !regroup.is_empty() {
            self.relocate_hunters(&regroup, now_ms);
            departed = true;
        }
        if departed {
            due_indices.retain(|&i| {
                let b = &self.bots[i];
                b.activity == "hunting" && b.next_resolve_ms <= now_ms
            });
        }
        let mut jobs = hunt::plan(
            self,
            &due_indices,
            now_ms,
            config.bot_population.background_party_enabled,
        );
        // EnterWorld can have published a group before its next interest
        // refresh. It belongs to the actor loop until the regular handoff.
        if between && !self.bot_visibility.tracked_is_empty() {
            jobs.retain(|j| {
                j.slots()
                    .iter()
                    .all(|&i| !self.bot_visibility.is_tracked(self.bots[i].id))
            });
        }
        // A saved solo hunter can be in town even with a valid field key.
        jobs.retain_mut(|j| j.assemble(self, world, now_ms));
        let before = self.work.cold_resolves;
        for job in &jobs {
            self.work.cold_resolves += job.slots().len() as u64;
            self.work.group_resolves += u64::from(job.slots().len() > 1);
        }
        for &idx in jobs.iter().flat_map(|job| job.slots()) {
            let bot = &mut self.bots[idx];
            if between {
                effects(
                    bot,
                    world,
                    now_ms,
                    &self.by_id,
                    &mut self.bot_visibility,
                    &mut self.work,
                );
            }
            hunt::Memory::import_timers(bot);
            if bot
                .profile
                .as_ref()
                .is_some_and(|p| p.hp_changed(bot.hp, bot.max_hp))
            {
                let kit = bot.profile.take().expect("bot profile was loaded").kit;
                profile::refresh(bot, world, kit, &[], false);
                self.bot_visibility.invalidate_stats(bot.id);
            }
        }
        self.work.peak_cold_batch = self
            .work
            .peak_cold_batch
            .max(self.work.cold_resolves - before);
        self.work.peak_us.cold_plan = self.work.peak_us.cold_plan.max(elapsed_us(timer));
        if !jobs.is_empty() {
            // Refreshes are bounded separately from the parallel combat budget.
            // Rotate the first candidate on saturated accelerated worlds.
            let began = Instant::now();
            let max_level = config.effective_max_level();
            // Jobs have disjoint member slots. Finish every cast and invalidate
            // the visible caches in roster order, then update only affected
            // profiles together before resolving the first attack.
            let mut changed = std::mem::take(&mut self.pacing.changed);
            let mut budget = allowance;
            let mut next = self.buff_cursor;
            for offset in 0..jobs.len() {
                let index = (self.buff_cursor + offset) % jobs.len();
                let job = &jobs[index];
                if job.rescue(self, world, now_ms, max_level)
                    || (job.assembling && !job.waiting_on_support(&self.bots))
                {
                    continue;
                }
                // A paid cast must get its release even if all new buff slots
                // have been used. Otherwise combat can stall for another sweep.
                if budget > 0 {
                    budget =
                        budget.saturating_sub(job.plan_opening(self, world, now_ms, &mut changed));
                    if budget == 0 {
                        next = index + 1;
                    }
                } else if job.waiting_on_support(&self.bots) {
                    job.plan_opening(self, world, now_ms, &mut changed);
                }
            }
            self.buff_cursor = next;
            let prep = elapsed_us(began);
            self.work.peak_us.buff_plan = self.work.peak_us.buff_plan.max(prep);
            let profiles = Instant::now();
            refresh_openings(&mut self.bots, world, &mut changed);
            self.work.peak_us.buff_profiles =
                self.work.peak_us.buff_profiles.max(elapsed_us(profiles));
            changed.clear();
            self.pacing.changed = changed;
            self.work.buff_us += elapsed_us(began);
            // Workers only read bots. Apply deltas after the join without
            // cloning inventories, names and skill lists for every resolve.
            let bots = &self.bots;
            // Preserve each worker's result buffer. One slice is one run for
            // exactly the participants that actually resolved together.
            let fighting = Instant::now();
            let prices = &self.hunt_prices;
            let deltas: Vec<_> = jobs
                .par_iter()
                .with_min_len(32)
                .map(|job| job.resolve_priced(bots, world, now_ms, &rates, max_level, prices))
                .collect();
            self.work.peak_us.cold_fights = self.work.peak_us.cold_fights.max(elapsed_us(fighting));
            let apply = Instant::now();
            for (job, results) in jobs.iter().zip(&deltas) {
                let separated = results.len() == 1 && self.bots[job.slots()[0]].party_id.is_some();
                for (_, d) in results {
                    if separated {
                        self.work.cold_separated_pulls += d.fight.kills + u64::from(d.fight.died);
                    }
                    if d.fight.died {
                        self.work.cold_party_deaths += u64::from(results.len() > 1);
                        self.work.cold_separated_deaths += u64::from(separated);
                        self.work.cold_group_deaths += u64::from(d.fight.died_to_group);
                    }
                }
                if results.len() > 1
                    && results
                        .iter()
                        .any(|(_, d)| !d.fight.no_prey || d.kills > 0 || d.fight.died)
                {
                    self.note_party_run(job.slots(), now_ms);
                    if self.party_outcome(results, now_ms) {
                        self.work.risk_party_blocks += 1;
                    }
                }
            }
            let mut stays = Vec::new();
            let mut level_changes = Vec::new();
            let mut projects = Vec::new();
            let mut rehunt = Vec::new();
            let mut declined = Vec::new();
            for (slot, mut delta) in deltas.into_iter().flatten() {
                for receipt in std::mem::take(&mut delta.fight.shared) {
                    receipt.settle(self);
                }
                if let Some(cursor) = delta.fight.party_cursor {
                    self.advance_turn(slot, cursor);
                }
                self.record_economy_round(world, slot, now_ms, delta.kills, delta.fight.died);
                let bot = &mut self.bots[slot];
                let level_changed = delta.level != bot.level;
                let class_changed = delta.class_id != bot.class_id;
                let kills_this_round = delta.kills;
                if delta.fight.kills > 0 && bot.material_team() {
                    projects.push(slot);
                }
                if let Some(cursor) = delta.fight.material_cursor {
                    bot.material_set_cursor(cursor);
                }
                let before_fight = bot.fight_facts();
                let blocked = bot.cold_outcome(&delta, now_ms);
                if blocked {
                    bot.signal(&mut self.trace, situations::Event::Dangerous, now_ms);
                }
                if delta.fight.no_prey {
                    bot.signal(&mut self.trace, situations::Event::Empty, now_ms);
                }
                self.work.risk_solo_blocks += u64::from(blocked);
                let sample = learning::Slice::read(bot, &mut delta, &self.hunt_prices);
                let wash = bot.wash_award(delta.exp, delta.fight.exp_lost);
                bot.check_fight(&mut self.trace,before_fight,now_ms);
                if wash > 0 {
                    self.work.karma_washed_cold += wash;
                    self.bot_visibility.invalidate_stats(bot.id);
                }
                if bot.clan_id > 0 {
                    self.finance.record(bot, &delta);
                }
                bot.exp = delta.exp;
                bot.sp = delta.sp;
                bot.adena = delta.adena;
                let stats = delta.fight;
                self.work.npc_kills += stats.kills;
                self.work.attacks += stats.hits;
                self.work.skill_uses += stats.skills;
                self.work.focus_casts += u64::from(stats.focus_casts);
                self.work.charge_spenders += u64::from(stats.charge_spenders);
                self.work.blow_attacks += u64::from(stats.blow_attacks);
                self.work.blows_landed += u64::from(stats.blows_landed);
                self.work.lethal_strikes += u64::from(stats.lethal_strikes);
                self.work.cold_debuff_rolls += u64::from(stats.cold_debuff_rolls);
                self.work.cold_debuffs += u64::from(stats.cold_debuffs);
                self.work.cold_holds += u64::from(stats.cold_holds);
                self.work.cold_periodic += u64::from(stats.cold_periodic);
                self.work.mob_debuffs += u64::from(stats.mob_debuffs);
                self.work.area_casts += u64::from(stats.area_casts);
                self.work.area_targets += u64::from(stats.area_targets);
                self.work.group_pulls += u64::from(stats.group_pulls);
                self.work.group_members += u64::from(stats.group_members);
                self.work.declined_groups += u64::from(stats.declined_groups);
                self.work.heals += stats.heals;
                self.work.solo_heals_in_fight += u64::from(stats.solo_heals);
                self.work.solo_heals_between += u64::from(stats.between_heals);
                for (helper, at) in stats.credited {
                    let player = !self.by_id.contains_key(&helper);
                    self.work.aid_memories +=
                        u64::from(bot.remember(helper, Interaction::Healed, player, at));
                }
                self.work.npc_attacks += stats.incoming;
                self.work.rest_ms += stats.rested_ms as u64;
                self.work.cold_rest_drinks += u64::from(stats.rest_drinks);
                self.work.retreats += u64::from(stats.retreated);
                if let Some(p) = bot.profile.as_ref().filter(|p| p.ammo.arrow != 0) {
                    self.work.arrows_used += stats.expenses.amount(p.ammo.arrow).unsigned_abs();
                }
                self.work.supplies_used += stats
                    .expenses
                    .edits
                    .iter()
                    .map(|e| e.amount.unsigned_abs())
                    .sum::<u64>();
                if let Some(book) = stats.effects {
                    bot.buffs = *book;
                    if stats.stats_changed {
                        super::super::buffs::recompute(bot, world);
                        self.bot_visibility.invalidate_stats(bot.id);
                    }
                }
                if stats.memory.is_some() || stats.died {
                    bot.buffs.charges = Default::default();
                    bot.buffs.potion = None;
                    bot.servitor = stats.pets.pet;
                }
                self.work.servitor_casts += u64::from(stats.pets.calls);
                self.work.servitor_hits += u64::from(stats.pets.hits);
                self.work.servitor_heals += u64::from(stats.pets.heals);
                self.work.servitor_buffs += u64::from(stats.pets.buffs);
                self.work.servitor_tanked += u64::from(stats.pets.tanked);
                self.work.servitor_deaths += u64::from(stats.pets.deaths);
                bot.hunt = stats.memory;
                self.work.soul_casts += u64::from(stats.soul_casts);
                self.work.soul_rolls += u64::from(stats.soul_rolls);
                self.work.soul_growth += u64::from(stats.soul_growth);
                self.work.soul_breaks += u64::from(stats.soul_breaks);
                bot.spend_bag(stats.expenses);
                let incoming = stats.material_cursor.is_some();
                let previous = incoming.then(|| bot.material_collected());
                let (stacks, value, transferred) =
                    bot.collect_appraised(world, delta.drops, &stats.gear_transfers);
                bot.check_stock(&mut self.trace, now_ms);
                bot.check_money(&mut self.trace, now_ms);
                self.work.party_gear_transfers += transferred;
                self.work.party_loot_checks += u64::from(stats.party_loot_checks);
                self.work.party_loot_redirects += u64::from(stats.party_loot_redirects);
                self.work.party_loot_refusals += u64::from(stats.party_loot_refusals);
                if let Some(before) = previous {
                    self.work.material_units += bot.material_collected().saturating_sub(before);
                }
                self.work.loot_stacks += stacks as u64;
                sample.apply(bot, value, &rates, now_ms);
                if stats.rested_ms > 0 && !stats.died && bot.judge_stay(now_ms) {
                    self.work.earning_disappointed += 1;
                    bot.signal(&mut self.trace, situations::Event::Disappointed, now_ms);
                }
                if bot.party_id.is_some()
                    && kills_this_round > 0
                    && !stats.died
                    && !blocked
                    && (bot.decisions.mind.woken & situations::STAY != 0
                        || bot.extra_stats.get("partyNeedEnded").and_then(Value::as_str) == bot.party_id.as_deref())
                {
                    stays.push(slot);
                }
                let old_level = bot.level;
                bot.kills = bot.kills.saturating_add(kills_this_round);
                bot.level = delta.level;
                bot.class_id = delta.class_id;
                if class_changed || level_changed {
                    bot.check_level(&mut self.trace, old_level, world, &self.hunt_index, &self.spots, now_ms);
                    if level_changed && bot.ordinary_party() {
                        level_changes.push(slot);
                    }
                    self.pending_training.insert(bot.id);
                }
                if class_changed {
                    // JS BotRoles.inferRole({ classId, characterId }): pass the
                    // bot id for split-kit futures and omit level.
                    bot.role = infer_role(&ActorRoleInput {
                        class_id: Some(i64::from(bot.class_id)),
                        level: None,
                        bot_character_id: Some(bot.id),
                    })
                    .to_string();
                }
                bot.max_hp = delta.max_hp;
                bot.max_mp = delta.max_mp;
                bot.hp = delta.hp;
                bot.mp = delta.mp;
                bot.kill_progress = delta.progress;
                if bot.recruit_review == Some(RecruitCheck::AfterPull)
                    && !stats.died
                    && bot.kill_progress == 0.
                    && bot.hunt.as_ref().is_none_or(|m| !m.engaged())
                {
                    bot.recruit_review = Some(RecruitCheck::Queued);
                    bot.next_review_ms = bot.next_review_ms.min(now_ms);
                }
                if bot.direct_hunt() {
                    bot.gear_progress(
                        &mut self.work,
                        now_ms,
                        bot.mob_id,
                        kills_this_round,
                        kills_this_round > 0 || stats.retreated || stats.died || stats.no_prey,
                    );
                }
                bot.flush_outcomes(&mut self.trace, now_ms);
                bot.last_resolved_ms = delta.last_resolved_ms;
                bot.next_resolve_ms = delta.next_resolve_ms;
                if stats.died {
                    self.work.pve_deaths += 1;
                    bot.death_event(&mut self.trace, now_ms, old_level, || {
                        if stats.killer > 0 {format!("npc:{}",stats.killer)}
                        else if stats.died_to_group {"party_fight".into()}
                        else {"unknown".into()}
                    });
                    "dead".clone_into(&mut bot.activity);
                    bot.activity_started_ms = now_ms;
                    super::super::revival::record_death(
                        bot,
                        world,
                        old_level,
                        stats.exp_lost,
                        Default::default(),
                        now_ms,
                    );
                    self.bot_visibility.invalidate_stats(bot.id);
                }
                if !stats.died && stats.rested_ms > 0 {
                    bot.rest_event(&mut self.trace, now_ms);
                }
                if stats.declined_groups != 0 {
                    declined.push(slot);
                }
                if !stats.no_prey
                    && (level_changed || stats.retreated || blocked)
                    && !bot.dead
                    && bot.observing_raid.is_none()
                    && !is_non_hunting_town_activity(&bot.activity)
                    && bot.activity != "siege"
                {
                    rehunt.push((slot, stats.retreated || blocked));
                }
                if bot.order_wait_until_ms > now_ms
                    && bot.kill_progress == 0.
                    && !bot.hunt.as_ref().is_some_and(|h| h.engaged())
                {
                    let clan = bot.clan_id;
                    self.wake_order(clan);
                }
            }
            if !projects.is_empty() {
                let mut seen = HashSet::new();
                for slot in projects {
                    self.won_material_fight(slot);
                    self.review_contract(world, slot, now_ms, &mut seen);
                }
            }
            self.settle_help();
            // All contributors have received the last fight's loot and XP.
            if !level_changes.is_empty() {
                for slot in level_changes {
                    self.party_levels_changed(slot, now_ms, &mut stays);
                }
                stays.sort_unstable();
                stays.dedup();
            }
            for slot in stays {
                self.review_stay(world, slot, now_ms, max_level);
            }
            self.relocate_hunters(&rehunt, now_ms);
            for slot in declined {
                self.find_prey(world, slot, now_ms);
            }
            self.work.peak_us.cold_apply = self.work.peak_us.cold_apply.max(elapsed_us(apply));
        }

        let micros = elapsed_us(timer);
        self.work.cold_us += micros;
        self.work.peak_us.cold = self.work.peak_us.cold.max(micros);
    }
}

/// Splitting the mutable slice at the median affected slot lets Rayon
/// operate on independent profiles. No world scan, unsafe indices, copied
/// inventories or per-actor tasks.
pub(super) fn refresh_openings(bots: &mut [BotState], w: &LoadedWorldData, changed: &mut [usize]) {
    const GRAIN: usize = 4;
    fn update(bots: &mut [BotState], w: &LoadedWorldData, slots: &[usize], first: usize) {
        if slots.len() < 2 * GRAIN {
            for &slot in slots {
                crate::game_server::bots::buffs::recompute(&mut bots[slot - first], w);
            }
            return;
        }
        let (a, b) = slots.split_at(slots.len() / 2);
        let pivot = b[0];
        let (left, right) = bots.split_at_mut(pivot - first);
        rayon::join(|| update(left, w, a, first), || update(right, w, b, pivot));
    }
    if changed.len() >= 2 * GRAIN {
        changed.sort_unstable();
        debug_assert!(changed.windows(2).all(|pair| pair[0] < pair[1]));
    }
    update(bots, w, changed, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_supply_frames_leave_no_holes_or_duplicate_charges_on_main_ticks() {
        let mut p = Pacing::default();
        assert!(!p.supply_window(0, 600));
        assert!(p.supply(1000, false));
        assert!(!p.supply_window(1000, 1499));
        assert!(p.supply_window(1000, 1500));
        assert!(p.supply(1500, true));
        assert!(!p.supply_window(1000, 1900));
        assert!(!p.supply(1900, true));
        assert!(!p.supply(2100, false));
        assert!(!p.supply_window(2100, 3100));
        assert!(p.supply(3100, false));
        assert!(p.supply_window(3100, 3980));
        assert!(p.supply(3980, true));
        assert!(p.supply(5100, false), "a long frame needs a fresh review");
        assert!(p.supply(6100, false));
    }

    #[test]
    fn cold_queue_prefers_overdue_hunters_and_preserves_stable_slot_order() {
        let deadlines = [1000, 90, 20, 80, 80, 80, 20];
        let mut slots = [0, 1, 2, 3, 4, 5, 6];
        let n = take_oldest(&mut slots, 4, |slot| deadlines[slot]);
        assert_eq!(&slots[..n], &[2, 3, 4, 6]);
        slots[n..].sort_unstable();
        assert_eq!(&slots[n..], &[0, 1, 5]);
        assert_eq!(take_oldest(&mut slots[n..], 4, |_| 0), 3);
        assert_eq!(take_oldest(&mut [], 4, |_| 0), 0);
    }

    #[test]
    fn periodic_saves_keep_their_cadence_while_trades_and_busy_receipts_take_priority() {
        use crate::game_server::tests::TempDirGuard;
        let dir = TempDirGuard::new("paced-save");
        let world = Arc::new(LoadedWorldData::minimal_builtin());
        let mut db = WorldStore::open(&dir.path.join("world.sqlite")).unwrap().0;
        db.set_world_data(std::sync::Arc::clone(&world));
        let store = Arc::new(Mutex::new(db));
        let mut config = SimulationConfig::default();
        config.bot_population.enabled = true;
        config.bot_population.starter_bots_per_race = 0;
        config.world_time_scale = 1.;
        let mut l = LivingWorld::default();
        l.initialize(&world, &config, &store, 1000);
        for seq in 2..5 {
            l.pending_spawns.push_back(PendingSpawn {
                seq,
                region: "human",
                local_index: seq,
                level_hint: Some(5),
                class_id_override: Some(0),
            });
        }
        l.seed_slice(&world, &store, 1000, 78, 3, 10_000);
        assert!(l.bots.len() >= 3);
        assert!(l.persist_tx.is_some());
        let id = l.bots[0].id;
        let other = l.bots[1].id;
        let initial = l.bots[0].adena;
        l.link_snapshot(other);
        {
            let _locked = store.lock().unwrap();
            l.poll_checkpoint(&store, 2000, 1., true, false);
            assert!(l.receipt.is_some()); // urgent only
            assert_eq!(l.pacing.checkpoint_at, Some(2000));
            assert_eq!(l.persist_cursor, 0);
            l.poll_checkpoint(&store, 2032, 1., true, true);
            assert_eq!(l.pacing.checkpoint_at, Some(2000));
            assert_eq!(l.persist_cursor, 0);
        }
        l.finish_checkpoint(true);
        assert!(!l.atomic_rows.contains_key(&other));
        assert_eq!(l.prepare_trade(&store, other, 2064), Some(l.bots[1].adena));
        assert_eq!(l.persist_cursor, 0);
        l.bots[0].adena += 37;
        l.poll_checkpoint(&store, 2180, 1., true, true);
        assert_eq!(l.pacing.checkpoint_at, None);
        assert_eq!(l.next_persist_ms, 3000); // no 180ms drift
        assert_eq!(l.persist_cursor, 1);
        l.finish_checkpoint(true);
        assert_eq!(
            store
                .lock()
                .unwrap()
                .load_bot_life_states()
                .into_iter()
                .find(|r| r.character_id == id)
                .unwrap()
                .adena,
            initial + 37
        );
        l.poll_checkpoint(&store, 3000, 1., true, false);
        assert!(l.receipt.is_none());
        l.poll_checkpoint(&store, 7400, 40., false, false); // stall, then change speed
        assert_eq!(l.next_persist_ms, 11400);
        assert_eq!(l.persist_cursor, 2);
        l.finish_checkpoint(true);
        assert_eq!(
            (
                l.work.checkpoint_slices,
                l.work.checkpoint_fallbacks,
                l.work.checkpoint_failures
            ),
            (1, 1, 0)
        );
    }

    #[test]
    fn queued_births_use_idle_frames_without_early_waves_or_partial_publication() {
        use crate::game_server::tests::TempDirGuard;
        let dir = TempDirGuard::new("idle-seed");
        let db = WorldStore::open(&dir.path.join("world.sqlite")).unwrap().0;
        let store = Arc::new(Mutex::new(db));
        let world = LoadedWorldData::minimal_builtin();
        let mut l = LivingWorld::default();
        let mut config = SimulationConfig::default();
        config.bot_population.enabled = true;
        l.initialized = true;
        l.last_tick_ms = 1000;
        for seq in 2..7 {
            l.pending_spawns.push_back(PendingSpawn {
                seq,
                region: "human",
                local_index: seq,
                level_hint: Some(5),
                class_id_override: Some(0),
            });
        }
        let revision = l.revision;
        let writer = store.lock().unwrap();
        assert_eq!(l.between_updates(&world, &config, &store, 1000), 0);
        l.between_updates(&world, &config, &store, 1032);
        assert_eq!((l.work.seed_deferred, l.revision), (1, revision));
        assert_eq!(l.pending_spawns.len(), 5);
        assert!(l.bots.is_empty());
        drop(writer);
        l.pacing.market_pending = true;
        l.between_updates(&world, &config, &store, 1064);
        assert!(l.bots.is_empty());
        l.pacing.market_pending = false;
        for step in 1..=5 {
            let before = l.bots.len();
            let version = l.revision;
            l.between_updates(&world, &config, &store, 1064 + step * 32);
            let n = l.bots.len();
            if before == 5 {
                assert_eq!(version, l.revision);
                continue;
            }
            assert!((1..=2).contains(&(n - before)));
            assert_eq!(n, store.lock().unwrap().load_bot_life_states().len());
            assert_eq!(version + 1, l.revision);
            assert_eq!(n + l.pending_spawns.len(), 5);
        }
        assert_eq!(l.bots.len(), 5);
        assert_eq!(
            (l.last_tick_ms, l.work.updates),
            (1000, 0)
        );
    }

    #[test]
    fn an_accelerated_roster_waits_for_spare_frames_but_cannot_starve() {
        let now = 9000;
        let next = now + PARTY_PERIOD;
        for phase in [Review::Rosters, Review::Fields] {
            assert!(phase.can_wait(now + 1_000, next, true, false));
            assert!(phase.can_wait(now + 2_000, next, true, false));
            assert!(!phase.can_wait(now + 3_000, next, true, false));
            assert!(!phase.can_wait(now + 2_000, next, true, true));
            assert!(!phase.can_wait(now + 1_000, next, false, false));
            assert!(!phase.can_wait(now - 1_000, next, true, false));
        }
        assert!(!Review::Idle.can_wait(now + 1_000, next, true, false));
    }

    #[test]
    fn reviews_stagger_once_and_drain_at_the_next_update_when_frames_are_skipped() {
        let mut r = Review::Idle;
        assert_eq!(r.advance(true, true, false), (false, false));
        assert_eq!(r.advance(false, true, true), (true, false));
        assert_eq!(r.advance(false, true, true), (false, true));
        assert_eq!(r.advance(false, true, true), (false, false));
        assert_eq!(r.advance(false, true, false), (false, false));
        assert_eq!(r.advance(true, true, false), (false, false));
        assert_eq!(r.advance(false, true, false), (true, true));
        assert_eq!(r.advance(true, true, false), (false, false));
        assert_eq!(r.advance(false, true, true), (true, false));
        assert_eq!(r.advance(false, false, false), (false, true));
        assert_eq!(r.advance(true, false, false), (true, true));
        assert_eq!(r, Review::Idle);
    }

    #[test]
    fn market_deadline_does_not_drift_or_repeat_when_a_free_frame_is_skipped() {
        let mut p = Pacing::default();
        let mut at = 0;
        assert!(p.market(&mut at, 1000, false)); // first ads
        assert_eq!(at, 6000);
        assert!(!p.market(&mut at, 6000, true));
        assert!(p.market_pending);
        assert_eq!(at, 11000);
        assert!(std::mem::take(&mut p.market_pending)); // idle frame
        assert!(!p.market(&mut at, 7000, true));
        assert!(!p.market(&mut at, 11000, true));
        assert!(p.market(&mut at, 12000, true)); // no idle frame
        assert_eq!(at, 16000);
        assert!(!p.market_pending);
        assert!(!p.market(&mut at, 16000, true));
        assert!(p.market(&mut at, 26000, true)); // two overdue polls collapse
        assert!(!p.market_pending);
        assert_eq!(at, 31000);
        assert!(!p.market(&mut at, 31000, true));
        assert!(p.market(&mut at, 32000, false));
        assert!(p.market(&mut at, 36000, false));
        assert!(!p.market_pending);
    }

    #[test]
    fn one_visit_per_quarter_and_the_same_budget_even_with_jitter() {
        let mut p = Pacing::default();
        assert!(!Pacing::enabled(1000, 1.));
        assert!(!Pacing::enabled(10000, 40.));
        assert!(Pacing::enabled(10000, 1.));
        assert_eq!(p.budget(1000, true), 64);
        let mut n = 0;
        for now in [1016, 1174, 1249, 1266, 1490, 1516, 1573, 1767, 1998, 2000] {
            let should_visit = matches!(now, 1266 | 1516 | 1767);
            assert_eq!(p.due(1000, now), should_visit);
            if should_visit {
                n += p.budget(now, true);
            }
        }
        n += p.budget(2000, true);
        assert_eq!(n, 64);
        assert!(!p.due(2000, 1800));
        assert_eq!(p.budget(1500, true), 64);
        assert_eq!(p.budget(3500, true), 64);
        assert_eq!(p.budget(3600, false), 64);
    }
}
