//! Recheck orders against the current roster and declarations. Expiry is
//! permission to head home. It never counts as arriving there.
use super::*;

impl LivingWorld {
    pub(super) fn store_order(&mut self, op: &Order) {
        if let Some(&i) = self.by_id.get(&op.members[0])
            && self.bots[i].on_duty(&op.party)
        {
            self.bots[i].extra_stats.insert(ORDER.into(), json!(op));
            self.link_snapshot(op.members[0]);
        }
    }
    fn release_order(&mut self, op: &Order, now: i64) {
        for id in &op.members {
            let Some(&i) = self.by_id.get(id) else {
                continue;
            };
            let b = &mut self.bots[i];
            if !b.on_duty(&op.party) {
                continue;
            }
            b.extra_stats.remove(ORDER);
            b.extra_stats.remove(ITEM);
            b.extra_stats.remove(DUTY);
            b.extra_stats.remove("nativeWarMobilized");
            b.extra_stats.remove("nativeClanSupply");
            self.link_snapshot(*id);
        }
        if op.task.is_some() {
            self.disband_field_parties(std::slice::from_ref(&op.party), &op.members);
            self.wake_order(op.clan);
        } else if let Some(c) = self.clans.iter().find(|c| c.id == op.clan)
            && let Some(&i) = self.by_id.get(&c.leader_id)
        {
            let id = c.leader_id;
            self.bots[i]
                .extra_stats
                .insert(op.cooldown().into(), json!(now));
            self.link_snapshot(id);
        }
        self.work.clan_returns += 1;
    }

    fn back_to_field(&mut self, op: &mut Order, now: i64) -> bool {
        let home = op.home.get(self).or_else(|| {
            op.members
                .iter()
                .filter_map(|id| self.by_id.get(id))
                .next()
                .and_then(|&i| {
                    self.hunt_index
                        .pick(&self.spots, self.bots[i].level, self.bots[i].id as u64)
                })
                .cloned()
        });
        let Some(home) = home else {
            // A removed map has no valid route. Do not teleport to stale coordinates.
            self.release_order(op, now);
            return false;
        };
        let goal = Destination::center(&home);
        let mut arrived = true;
        for id in &op.members {
            let Some(&i) = self.by_id.get(id) else {
                continue;
            };
            let b = &mut self.bots[i];
            if !b.on_duty(&op.party) || b.party_id.as_ref() != Some(&op.party) {
                continue;
            }
            if b.dead
                || b.activity == "pvp"
                || self.bot_visibility.is_pve_active(*id)
                || self.bot_visibility.is_retaliating(*id)
            {
                arrived = false;
                continue;
            }
            if b.errand.is_some() {
                arrived = false;
                continue;
            }
            if b.activity != "hunting" {
                arrived = false;
                continue;
            }
            if b.spot_id == home.key
                && b.loc_z.abs_diff(goal.2) <= 300
                && (b.loc_x as f64 - goal.0 as f64).hypot(b.loc_y as f64 - goal.1 as f64) <= 295.
            {
                continue;
            }
            arrived = false;
            economy::travel_to_field(b, &home, now);
            self.link_snapshot(*id);
        }
        if arrived {
            self.release_order(op, now);
        }
        !arrived
    }

    pub(super) fn advance_order(
        &mut self,
        w: &LoadedWorldData,
        cfg: &SimulationConfig,
        op: &mut Order,
        now: i64,
    ) -> bool {
        if op.returning {
            return self.back_to_field(op, now);
        }
        let roster: Vec<_> = op
            .members
            .iter()
            .map(|id| self.by_id.get(id).copied())
            .collect();
        let clan = self.clans.iter().find(|c| c.id == op.clan);
        let active = op.task.is_some()
            || cfg.bot_population.enabled
                && cfg.clan_simulation.enabled
                && cfg.bot_population.background_party_enabled
                && clan.is_some()
                && op.enemy_id().map_or_else(
                    || clan.is_some_and(|c| c.level == 2),
                    |enemy| cfg.clan_wars.enabled && self.mutual(op.clan, enemy),
                );
        let mut present = [false; 9];
        let mut ids = [0.; 9];
        let mut hp = [0.; 9];
        let mut ready = true;
        let mut mark = false;
        for (n, i) in roster.iter().enumerate() {
            let Some(i) = i else { continue };
            let b = &self.bots[*i];
            present[n] = b.on_duty(&op.party) && b.party_id.as_ref() == Some(&op.party);
            ids[n] = b.clan_id as f64;
            hp[n] = if b.dead { 0. } else { b.hp };
            mark |= op.task.is_none() && op.enemy.is_none() && b.spare(MARK) > 0;
            ready &= !b.dead
                && b.errand.is_none()
                && b.activity == "hunting"
                && b.spot_id == op.target.key
                && near(loc(b), op.target.loc);
        }
        let mut end = war::operation_outcome(
            active,
            op.clan as f64,
            &present[..roster.len()],
            &ids[..roster.len()],
            &hp[..roster.len()],
            op.expires as f64,
            now as f64,
        )
        .is_some()
            || mark
            || op.target.get(self).is_none();
        if !end
            && ready
            && let Some(enemy) = op.enemy_id()
        {
            let from = roster[0].expect("party route starts with a leader");
            let observer = &self.bots[from];
            let seen = self.campaign.grid.around(loc(observer)).find(|&i| {
                let b = &self.bots[i];
                !b.dead
                    && b.hp > 0.
                    && b.clan_id == enemy
                    && observer.phase == b.phase
                    && near(loc(observer), loc(b))
                    && (observer.phase == "cold"
                        || self.bot_visibility.is_tracked(observer.id)
                            && self.bot_visibility.is_tracked(b.id))
            });
            if let Some(to) = seen {
                if op.quiet_since.take().is_some() {
                    self.store_order(op)
                }
                if cfg.bot_population.pvp_aggression > 0.
                    && self.begin_bout(w, from, to, true, true, now)
                {
                    self.work.war_engagements += 1;
                }
            } else if let Some(since) = op.quiet_since {
                end = now.saturating_sub(since) >= CLEAR;
            } else {
                op.quiet_since = Some(now);
                self.store_order(op);
            }
        }
        if !end && ready {
            for &i in roster.iter().flatten() {
                let id = self.bots[i].id;
                if !self.bot_visibility.is_pve_active(id)
                    && !self.bot_visibility.is_retaliating(id)
                    && economy::clan_supply(w, &self.suppliers, &mut self.bots[i], op.started, now)
                {
                    self.link_snapshot(id);
                    self.work.clan_supply_trips += 1;
                    break;
                }
            }
        }
        if end && op.task.is_some() {
            self.wake_order(op.clan);
            return true;
        }
        if end {
            op.returning = true;
            for &i in roster.iter().flatten() {
                if self.bots[i]
                    .extra_stats
                    .remove("nativeClanSupply")
                    .is_some()
                {
                    self.link_snapshot(self.bots[i].id);
                }
            }
            self.store_order(op);
            return self.back_to_field(op, now);
        }
        true
    }
}
