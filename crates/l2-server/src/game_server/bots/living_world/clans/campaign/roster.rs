//! Prefer an intact hunting group. A new expedition only draws unassigned
//! hunters, keeping player parties, raids and other clan work exclusive.
use super::*;
use l2_clan_core::goal;

fn role(b: &BotState) -> u8 {
    match b.role.as_str() {
        "healer" => 0,
        "buffer" => 1,
        "tank" => 2,
        _ => 3,
    }
}
impl LivingWorld {
    fn select_squad(
        &self,
        c: &SimClan,
        war_order: bool,
        min: usize,
        max: usize,
        level: i32,
    ) -> Option<Vec<i64>> {
        let available = |id: i64| {
            let Some(&i) = self.by_id.get(&id) else {
                return false;
            };
            let b = &self.bots[i];
            b.clan_id == c.id
                && b.level >= level
                && b.war_ready(false)
                // A recovered solo hunter can join a Blood Mark expedition
                // between hunts. Keep war orders and existing parties exclusive.
                && (b.activity == "hunting"
                    || (!war_order && b.party_id.is_none() && b.activity == "resting"))
                && b.observing_raid.is_none()
                && !b.clan_duty()
                && self.owns_balances(b)
                && !self.bot_visibility.is_pve_active(id)
                && !self.bot_visibility.is_retaliating(id)
        };
        let mut free = Vec::new();
        for &id in &c.members {
            if !available(id) {
                continue;
            }
            let b = &self.bots[self.by_id[&id]];
            if b.party_id.is_none() {
                free.push(b);
                continue;
            }
            let Some(group) = self.hunting_party(id) else {
                continue;
            };
            if group.first() != Some(&id)
                || !(min..=max).contains(&group.len())
                || !group.iter().all(|&id| available(id))
            {
                continue;
            }
            let members: Vec<_> = group.iter().map(|id| &self.bots[self.by_id[id]]).collect();
            if select(&members, war_order, min, max).len() == members.len() {
                return Some(group.to_vec());
            }
        }
        if free.len() < min {
            return None;
        }
        let chosen = select(&free, war_order, min, max);
        (chosen.len() >= min).then_some(chosen)
    }

    pub(super) fn plan_order(&self, i: usize, cfg: &SimulationConfig, now: i64) -> Option<Order> {
        let c = &self.clans[i];
        let leader = &self.bots[*self.by_id.get(&c.leader_id)?];
        let rules = &cfg.clan_wars;
        let last = |k| {
            leader
                .extra_stats
                .get(k)
                .and_then(Value::as_i64)
                .filter(|&t| t <= now)
        };
        let (enemy, target, min, max, level) = if rules.enabled && !c.at_war_with.is_empty() {
            let counter = self.counterattack(c.id, now);
            let mut seen = self.sightings(c.leader_id, now, rules.intel_ttl_ms);
            seen.sort_by_key(|s| std::cmp::Reverse((Some(s.enemy_clan_id) == counter, s.at)));
            let s = seen.into_iter().find(|s| {
                self.mutual(c.id, s.enemy_clan_id) && {
                    let cooldown = if Some(s.enemy_clan_id) == counter {
                        rules.counterattack_cooldown_ms
                    } else {
                        rules.operation_cooldown_ms
                    };
                    last(LAST_WAR).is_none_or(|t| now.saturating_sub(t) >= cooldown)
                }
            })?;
            let dest = Destination {
                key: s.spot_id.clone(),
                loc: s.loc,
            };
            dest.get(self)?;
            (Some(s), dest, rules.min_members, rules.max_members, 1)
        } else if c.level == 2 {
            if last(LAST_MARK).is_some_and(|t| now.saturating_sub(t) < 600_000)
                || c.members
                    .iter()
                    .filter_map(|id| self.by_id.get(id))
                    .any(|&slot| self.bots[slot].spare(MARK) > 0)
            {
                return None;
            }
            let index = (hash64(c.id as u64 ^ (now / 900_000) as u64) as usize)
                % self.campaign.queens.len().max(1);
            let s = self.spots.get(*self.campaign.queens.get(index)?)?;
            let goal = Destination::home(s, Destination::center(s));
            (
                None,
                goal,
                3,
                9,
                goal::operation_level_threshold(s.npc_level, 5.) as i32,
            )
        } else {
            return None;
        };
        let max = max.min(usize::from(cfg.bot_population.party_max_size));
        if max < min {
            return None;
        }
        let members = self.select_squad(c, enemy.is_some(), min, max, level)?;
        let b = &self.bots[self.by_id[&members[0]]];
        let origin = self.hunt_index.saved(&self.spots, &b.spot_id)?;
        let home = Destination::home(origin, loc(b));
        let party = b
            .party_id
            .clone()
            .unwrap_or_else(|| format!("native_party_{}", self.party_seq.wrapping_add(1)));
        Some(Order {
            clan: c.id,
            party,
            members,
            enemy,
            task: None,
            home,
            target,
            started: now,
            expires: now.saturating_add(rules.operation_ms),
            returning: false,
            quiet_since: None,
        })
    }

    pub(super) fn deploy(
        &mut self,
        index: usize,
        order: Order,
        db: &mut WorldStore,
        now: i64,
    ) -> io::Result<()> {
        let Some(dest) = order.target.get(self) else {
            return Ok(());
        };
        let owner = self.clans[index].account();
        let fresh = self.bots[self.by_id[&order.members[0]]].party_id.is_none();
        // Stage only the 3..9 departing actors. A rejected order cannot
        // move the live party, spend its travel funds or publish its route.
        let mut staged = Vec::with_capacity(order.members.len());
        for (rank, id) in order.members.iter().enumerate() {
            let slot = self.by_id[id];
            let mut b = self.bots[slot].clone();
            if b.clan_id != owner.clan
                || !self.owns_balances(&b)
                || b.clan_duty()
                || !b.war_ready(false)
                || if fresh {
                    b.party_id.is_some()
                } else {
                    b.party_id.as_ref() != Some(&order.party)
                }
            {
                return Ok(());
            }
            b.party_id = Some(order.party.clone());
            b.extra_stats.insert("nativePartySlot".into(), json!(rank));
            b.extra_stats.insert(DUTY.into(), json!(order.party));
            if order.enemy.is_some() {
                b.extra_stats
                    .insert("nativeWarMobilized".into(), Value::Bool(true));
            }
            if rank == 0 {
                b.extra_stats.insert(ORDER.into(), json!(&order));
            }
            if let Some(h) = b.hunt.take() {
                h.release(&mut b);
            }
            b.kill_progress = 0.;
            economy::travel_to_field(&mut b, &dest, now);
            if b.errand.is_none() {
                return Ok(());
            }
            staged.push((slot, b));
        }
        let rows: Vec<_> = staged.iter().map(|(_, b)| bot_life_row(b, now)).collect();
        let changes: Vec<_> = staged.iter().map(|(_, b)| b.bag.changes(b.id)).collect();
        let added = db.deploy_clan_party(owner, &rows, &changes, order.enemy_id(), now)?;
        for (i, b) in staged {
            self.bots[i] = b;
        }
        self.accept_clan_batch(&rows, added);
        if fresh {
            self.party_seq = self.party_seq.wrapping_add(1);
            let slot = self.parties.len();
            for &id in &order.members {
                self.party_slots.insert(id, slot);
            }
            self.parties.push(SimParty {
                id: order.party.clone(),
                members: order.members.clone(),
            });
        }
        if order.enemy.is_some() {
            self.work.war_expeditions += 1
        } else {
            self.work.mark_expeditions += 1
        }
        self.campaign.active.insert(order.clan, order);
        Ok(())
    }
}

fn select(bots: &[&BotState], war_order: bool, min: usize, max: usize) -> Vec<i64> {
    if war_order {
        let roles: Vec<_> = bots.iter().map(|b| role(b)).collect();
        let levels: Vec<_> = bots.iter().map(|b| b.level as f64).collect();
        return war::select_roster(&roles, &levels, min, max)
            .iter()
            .map(|&i| bots[i as usize].id)
            .collect();
    }
    let entries: Vec<_> = bots
        .iter()
        .map(|b| goal::OperationMemberInput {
            id: b.id as f64,
            role: b.role.clone(),
            level: b.level as f64,
            available: true,
        })
        .collect();
    if !goal::has_ready_roles(&entries, min) {
        return vec![];
    }
    goal::operation_members(&entries, max as f64, 9.)
        .into_iter()
        .map(|id| id as i64)
        .collect()
}
