//! Ordinary hunters earn their way out of positive karma. They do not
//! acquire a scripted PK profile, or leave a party to do so.
use super::*;

impl BotState {
    /// The accepted award is capped at the world's level limit. A later
    /// death in the same resolution has a separate C4 wash of its own.
    pub(in crate::game_server::bots) fn wash_award(&mut self, after: i64, lost: i64) -> u64 {
        if self.karma <= 0 {
            return 0;
        }
        let earned = after
            .saturating_add(lost.max(0))
            .saturating_sub(self.exp)
            .max(0);
        let wash = l2_cold_world_core::karma::karma_lost_for_experience(self.karma, earned, self.level);
        self.apply_wash(wash)
    }
    pub(in crate::game_server::bots) fn apply_wash(&mut self, wash: i32) -> u64 {
        let delta = self.karma.max(0).min(wash.max(0));
        if delta > 0 {
            self.karma -= delta;
            let tally = self.tally();
            self.extra_stats
                .entry("nativeTally")
                .or_insert_with(|| serde_json::json!(tally));
        }
        delta as u64
    }
}

fn distance(b: &BotState, s: &BotSpot) -> f64 {
    flat_dist(b.loc_x.into(), b.loc_y.into(), s.x.into(), s.y.into())
}

impl LivingWorld {
    fn washing_field<'a>(&'a self, w: &LoadedWorldData, b: &BotState) -> Option<&'a BotSpot> {
        let eligible = |s: &BotSpot| {
            s.npc_exp > 0.
                && s.npc_level >= f64::from((b.level - 8).max(1))
                && s.npc_level <= f64::from(b.level)
                && s.habitat.ground.allows(b)
                && b.risk.permits(&self.hunt_index, &self.spots, b.level, s)
                && !w.zones.is_in_peace_zone(s.x.into(), s.y.into(), Some(s.z))
                && grounds::earning::local(b, s)
        };
        let near = |s: &BotSpot| distance(b, s) < 4500.;
        if let Some(own) = self.hunt_index.saved(&self.spots, &b.spot_id)
            && near(own)
            && !w
                .zones
                .is_in_peace_zone(b.loc_x.into(), b.loc_y.into(), Some(b.loc_z))
        {
            // ColdKarmaPolicy.targetForSpot prefers the lowest eligible
            // level, then lowest NPC ID. A legacy point may lack siblings.
            if let Some(local) = self
                .hunt_index
                .arrivals(&self.spots, &b.spot_id)
                .chain(std::iter::once(own))
                .filter(|s| near(s) && eligible(s))
                .min_by_key(|s| (s.npc_level as i32, s.npc_id, s.key != b.spot_id))
            {
                return Some(local);
            }
        }
        // Reuse the server's level bands. This search runs only on loss
        // of the home ground, never during an existing fight or walk.
        let target = (b.level - 4).max(1);
        self.hunt_index
            .choices(target)
            .iter()
            .chain(self.hunt_index.choices(b.level))
            .chain(self.hunt_index.choices((b.level - 8).max(1)))
            .filter_map(|&i| self.spots.get(i))
            .filter(|s| eligible(s))
            .min_by(|a, c| {
                let score = |s: &BotSpot| {
                    distance(b, s)
                        + s.habitat
                            .pulls
                            .as_ref()
                            .map_or(0., |p| (p.mean - 1.).max(0.) * 3500.)
                };
                score(a)
                    .total_cmp(&score(c))
                    .then_with(|| a.npc_level.total_cmp(&c.npc_level))
                    .then(a.npc_id.cmp(&c.npc_id))
            })
    }

    pub(super) fn route_karma(&mut self, w: &LoadedWorldData, slot: usize, now: i64) {
        let b = &self.bots[slot];
        if b.karma <= 0
            || b.dead
            || is_seated_bot(b)
            || b.errand.is_some()
            || b.clan_duty()
            || b.observing_raid.is_some()
            || b.activity == "siege"
            || matches!(b.activity.as_str(), "party_companion" | "olympiad")
            || b.fetching()
            || b.activity == "pvp"
            || self.bot_visibility.is_pve_active(b.id)
            || self.bot_visibility.is_retaliating(b.id)
            || self.services.booked(b.id)
        {
            return;
        }
        // An actor may have entered a group or started a fight on the
        // last leg. Still record a completed walk before deferring a new one.
        let busy = b.party_id.is_some()
            || b.hunt.as_ref().is_some_and(|m| m.engaged())
            || b.kill_progress > 0.;
        if b.activity != "hunting" || b.profile.is_none() || self.spots.is_empty() {
            self.floran(slot, now, !busy);
            return;
        }
        if busy || b.order_wait_until_ms > now {
            return;
        }
        let Some(target) = self.washing_field(w, b) else {
            let b = &mut self.bots[slot];
            b.order_wait_until_ms = now.saturating_add(30_000);
            reset_bot_resolve_window(b, now);
            self.work.karma_rests += 1;
            return;
        };
        let near = distance(b, target) < 4500.
            && !w
                .zones
                .is_in_peace_zone(b.loc_x.into(), b.loc_y.into(), Some(b.loc_z));
        if near && b.spot_id == target.key && b.mob_id == target.npc_id {
            return;
        }
        let Some(s) = self.hunt_index.saved(&self.spots, &target.key) else {
            return;
        };
        let b = &mut self.bots[slot];
        if near {
            sync_bot_spot_location(b, s, false);
            reset_bot_resolve_window(b, now);
        } else {
            economy::travel_to_field(b, s, now);
            self.work.karma_walks += 1;
        }
    }

    /// Non-hunting actors and old worlds without hunting points can
    /// still use Floran Village. Reaching the town is a physical walk.
    fn floran(&mut self, slot: usize, now_ms: i64, can_depart: bool) {
        let Some(floran) = l2_world_data::restart::town("floran_village") else {
            return;
        };
        let floran_coords = (floran.loc_x, floran.loc_y, floran.loc_z);
        let bot = &mut self.bots[slot];
        let already_floran = bot.town.eq_ignore_ascii_case("floran_village")
            || bot.town.eq_ignore_ascii_case(floran.name);
        if already_floran {
            return;
        }
        let dist_to_floran = flat_dist(
            f64::from(bot.loc_x),
            f64::from(bot.loc_y),
            f64::from(floran_coords.0),
            f64::from(floran_coords.1),
        );
        if dist_to_floran <= l2_bot_travel_core::cold_trip_safety::TOWN_RADIUS {
            bot.town = floran.name.to_string();
            bot.current_region = floran.key.to_string();
            return;
        }
        if !can_depart {
            return;
        }
        let floran_backoff =
            self.geo_failed_until
                .get(&bot.id)
                .is_some_and(|&(failed_goal, until)| {
                    now_ms < until
                        && flat_dist(
                            f64::from(failed_goal.0),
                            f64::from(failed_goal.1),
                            f64::from(floran_coords.0),
                            f64::from(floran_coords.1),
                        ) <= 64.0
                });
        if floran_backoff {
            return;
        }
        let final_goal = bot_final_goal(bot);
        let goal_near_floran = flat_dist(
            f64::from(final_goal.0),
            f64::from(final_goal.1),
            f64::from(floran_coords.0),
            f64::from(floran_coords.1),
        ) <= 64.0;
        let already_heading_to_floran = goal_near_floran
            && (bot.move_ends_ms > now_ms
                || !bot.route.is_empty()
                || self.pending_geo_bots.contains(&bot.id));
        if already_heading_to_floran {
            return;
        }
        let start_town =
            l2_world_data::restart::closest_town(bot.loc_x, bot.loc_y, Some(bot.loc_z));
        let start_coords = (start_town.loc_x, start_town.loc_y, start_town.loc_z);
        // First evaluate the requested town; `trip_town_plan` refuses non-Floran
        // destinations when `closes_towns(bot.karma)` is true.
        let requested = plan_bot_town_trip(
            bot,
            &bot.town,
            (bot.target_x, bot.target_y, bot.target_z),
            start_coords,
            true,
            1.0,
            false,
        );
        if requested.is_none() {
            if let Some(fallback) = plan_bot_town_trip(
                bot,
                floran.key,
                floran_coords,
                start_coords,
                false,
                0.0,
                false,
            ) {
                bot.target_x = floran_coords.0;
                bot.target_y = floran_coords.1;
                bot.target_z = floran_coords.2;
                bot.move_from = (bot.loc_x, bot.loc_y, bot.loc_z);
                bot.move_started_ms = now_ms;
                bot.move_ends_ms = if bot.phase == "hot" {
                    now_ms
                } else {
                    now_ms + fallback.duration_ms.max(1_000.0) as i64
                };
                bot.route.clear();
                reset_move_progress(bot, now_ms);
            }
        }
    }
}

#[cfg(test)]
mod tests;
