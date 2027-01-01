//! An encounter owns the actors until a casualty, withdrawal or deadline.
//! Stepping advances at most one second and never grants an offline attack.
//! The roster, CP and next actions survive hot handoff and checkpoints.
use super::*;
use crate::game_server::bots::{recovery, revival};
use contest::{ConflictRole, ConflictSideInput};
use l2_cold_world_core::rng::{ColdRng, FastRng};
mod actions;

#[derive(Clone, Serialize, Deserialize)]
struct Fighter {
    id: i64,
    side: u32,
    cp: f64,
    ready: i64,
    caution: f64,
    last: i64,
    last_at: i64,
    struck: Vec<i64>,
    #[serde(default)]
    cast: Option<hunt::Paid>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Encounter {
    id: u64,
    roster: Vec<Fighter>,
    principals: [i64; 2],
    started: i64,
    expires: i64,
    last: i64,
    rng: u64,
    actions: u32,
    extensions: u8,
    war: bool,
    // A revenge party opens on side 0. In a spot contest the challenger
    // is on side 1. Preserve responsibility across restarts.
    #[serde(default)]
    revenge: bool,
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn share_encounter_interest(
        &self,
        flags: &mut [activation::Mode],
    ) {
        use activation::Mode;
        for fight in &self.contests.bouts {
            let slots = || {
                fight
                    .roster
                    .iter()
                    .filter_map(|f| self.by_id.get(&f.id).copied())
            };
            if let Some(mode) = slots().map(|i| flags[i]).max().filter(|m| m.live()) {
                for i in slots() {
                    if self.bots[i].activity == "pvp" {
                        flags[i] = if mode == Mode::Finishing {
                            mode
                        } else {
                            Mode::Roster
                        };
                    }
                }
            }
        }
    }

    pub(in crate::game_server::bots::living_world) fn begin_bout(
        &mut self,
        world: &LoadedWorldData,
        a: usize,
        b: usize,
        war: bool,
        revenge: bool,
        now: i64,
    ) -> bool {
        let groups = [self.side_at(a), self.side_at(b)];
        let pair = [self.bots[a].id, self.bots[b].id];
        if groups.iter().map(Vec::len).sum::<usize>() > contest::MAX_CONFLICT_ROSTER
            || self.same_hunt(pair[0], pair[1])
            || a == b
        {
            return self.refuse_conflict("roster");
        }
        let addresses = groups.each_ref().map(|ids| {
            ids.iter()
                .map(|&i| {
                    let actor = &self.bots[i];
                    rules::PvpAllowedMember {
                        phase_cold: actor.phase == "cold",
                        hp: actor.hp,
                        loc_x: actor.loc_x as f64,
                        loc_y: actor.loc_y as f64,
                        in_peace_zone: world.zones.is_in_peace_zone(
                            actor.loc_x as f64,
                            actor.loc_y as f64,
                            Some(actor.loc_z),
                        ),
                        clan_id: actor.clan_id as f64,
                    }
                })
                .collect::<Vec<_>>()
        });
        if !rules::cold_pvp_allowed(&addresses[0], &addresses[1], war) {
            return self.refuse_conflict("protected");
        }
        if groups.iter().flatten().any(|&i| {
            !self.bots[i].available_for_contest(world, now)
                || self.bot_visibility.is_pve_active(self.bots[i].id)
                || self.bot_visibility.is_retaliating(self.bots[i].id)
        }) {
            self.work.spot_busy += 1;
            return self.refuse_conflict("engaged");
        }
        let principals = [&self.bots[a], &self.bots[b]];
        if !contest::is_nearby(
            principals[0].loc_x.into(),
            principals[0].loc_y.into(),
            principals[0].loc_z.into(),
            principals[1].loc_x.into(),
            principals[1].loc_y.into(),
            principals[1].loc_z.into(),
        ) {
            return self.refuse_conflict("distance");
        }
        let sides = [0, 1].map(|side| {
            let ids = groups[side]
                .iter()
                .map(|&i| self.bots[i].id as f64)
                .collect::<Vec<_>>();
            ConflictSideInput {
                principal_id: pair[side] as f64,
                party_leader_id: (ids.len() > 1).then(|| ids[0]),
                member_ids: ids,
            }
        });
        let id = hash64(pair[0] as u64 ^ (pair[1] as u64).rotate_left(32) ^ now as u64);
        let mut rng = FastRng::from_seed(id);
        let Ok(vote) = contest::select_conflict_roles(
            &sides,
            war,
            |side, id| {
                let ally = pair[side];
                let other = pair[1 - side];
                let b = &self.bots[self.by_id[&(id as i64)]];
                let mates = self.feelings(id as i64, ally, now).0;
                let enemies = self.feelings(id as i64, other, now).0;
                let mutual = enemies.war_mutual;
                Some((social::persona(b), mates, enemies, true, mutual))
            },
            || rng.next_f64(),
        ) else {
            return self.refuse_conflict("participants");
        };
        self.commit_bout(pair, groups, vote, war, revenge, now, rng.checkpoint())
    }

    /// A visible brawl and a background encounter use the same checkpoint
    /// format and combat loop. Only the admission rules and vote differ.
    pub(in crate::game_server::bots) fn visible_bout(
        &mut self,
        w: &LoadedWorldData,
        pair: [i64; 2],
        vote: contest::ConflictSelectionOut,
        war: bool,
        now: i64,
    ) -> bool {
        let [Some(&a), Some(&b)] = pair.map(|id| self.by_id.get(&id)) else {
            return false;
        };
        let groups = [self.side_at(a), self.side_at(b)];
        if a == b
            || self.same_hunt(pair[0], pair[1])
            || groups.iter().map(Vec::len).sum::<usize>() > contest::MAX_CONFLICT_ROSTER
            || groups[0].iter().any(|&i| {
                groups[1].iter().any(|&j| {
                    let clan = self.bots[i].clan_id;
                    clan > 0 && clan == self.bots[j].clan_id
                })
            })
            || groups.iter().flatten().any(|&i| {
                let p = &self.bots[i];
                p.phase != "hot"
                    || p.activity != "hunting"
                    || p.profile.is_none()
                    || p.dead
                    || p.hp <= 0.
                    || p.clan_duty()
                    || p.observing_raid.is_some()
                    || p.errand.is_some()
                    || !self.bot_visibility.is_tracked(p.id)
                    || self.bot_visibility.is_retaliating(p.id)
                    || self
                        .bot_visibility
                        .pve
                        .get(&p.id)
                        .is_some_and(|v| v.casting())
                    || p.extra_stats
                        .get("nativeConflictUntil")
                        .and_then(Value::as_i64)
                        .is_some_and(|v| v > now)
                    || w.zones
                        .is_in_peace_zone(p.loc_x.into(), p.loc_y.into(), Some(p.loc_z))
            })
        {
            return self.refuse_conflict("hot protected");
        }
        if vote.roles.len() != groups[0].len() + groups[1].len()
            || groups.iter().flatten().any(|&i| {
                !vote
                    .roles
                    .iter()
                    .any(|(id, _)| *id == self.bots[i].id as f64)
            })
            || !contest::is_nearby(
                self.bots[a].loc_x.into(),
                self.bots[a].loc_y.into(),
                self.bots[a].loc_z.into(),
                self.bots[b].loc_x.into(),
                self.bots[b].loc_y.into(),
                self.bots[b].loc_z.into(),
            )
        {
            return self.refuse_conflict("hot roster");
        }
        let seed = hash64(pair[0] as u64 ^ (pair[1] as u64).rotate_left(32) ^ now as u64);
        self.commit_bout(
            pair,
            groups,
            vote,
            war,
            true,
            now,
            FastRng::from_seed(seed).checkpoint(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_bout(
        &mut self,
        pair: [i64; 2],
        groups: [Vec<usize>; 2],
        vote: contest::ConflictSelectionOut,
        war: bool,
        revenge: bool,
        now: i64,
        rng: u64,
    ) -> bool {
        let principals = pair.map(|id| &self.bots[self.by_id[&id]]);
        let id = hash64(pair[0] as u64 ^ (pair[1] as u64).rotate_left(32) ^ now as u64);
        if vote.deescalated {
            return self.refuse_conflict("deescalated");
        }
        let mut roster = Vec::new();
        for (id, role) in vote.roles {
            if matches!(role, ConflictRole::Deescalate | ConflictRole::StandAside) {
                continue;
            }
            let id = id as i64;
            let slot = self.by_id[&id];
            let actor = &self.bots[slot];
            let side = u32::from(groups[1].contains(&slot));
            let leader = principals[side as usize];
            if actor.spot_id != leader.spot_id
                || !contest::is_nearby(
                    leader.loc_x.into(),
                    leader.loc_y.into(),
                    leader.loc_z.into(),
                    actor.loc_x.into(),
                    actor.loc_y.into(),
                    actor.loc_z.into(),
                )
            {
                return self.refuse_conflict("party away");
            }
            let max = actor.loaded_profile().max_cp;
            let cp = self
                .bot_visibility
                .tracked_cp(id)
                .map_or_else(|| actor.carry_cp(max, now), |(cp, _)| cp.min(max));
            let delay = if id == pair[usize::from(!revenge)] {
                0
            } else {
                250
            };
            roster.push(Fighter {
                id,
                side,
                cp,
                ready: now + delay,
                caution: social::persona(actor).caution,
                last: 0,
                last_at: 0,
                struck: vec![],
                cast: None,
            });
        }
        let mut fight = Encounter {
            id,
            principals: pair,
            roster,
            started: now,
            last: now,
            war,
            revenge,
            rng,
            expires: now + rules::COLD_PVP_MAX_DURATION_MS as i64,
            actions: 0,
            extensions: 0,
        };
        // Do not let a responder act first because the actual initiator
        // is still in the recovery window of a PvE swing.
        let opener = pair[usize::from(!revenge)];
        let mut opens = now;
        for f in &mut fight.roster {
            if let Some(pve) = self.bot_visibility.pve.get(&f.id) {
                f.ready = f.ready.max(pve.next_action_ms.min(i64::MAX as u64) as i64);
            }
            let bot = &mut self.bots[self.by_id[&f.id]];
            if let Some(h) = bot.hunt.take() {
                h.release(bot)
            }
            if let Some(&(_, until)) = bot
                .buffs
                .cooldown
                .iter()
                .find(|v| v.0 == recovery::ACTION_LOCK)
            {
                f.ready = f.ready.max(until as i64)
            }
            if f.id == opener {
                opens = f.ready;
            }
            "pvp".clone_into(&mut bot.activity);
            bot.activity_started_ms = now;
            bot.extra_stats
                .insert("nativeEncounterId".into(), json!(id));
            bot.route.clear();
            bot.move_ends_ms = now;
            (bot.target_x, bot.target_y, bot.target_z) = (bot.loc_x, bot.loc_y, bot.loc_z);
            reset_bot_resolve_window(bot, now);
        }
        if opens > now && self.bot_visibility.is_tracked(opener) {
            for f in &mut fight.roster {
                if f.id != opener {
                    f.ready = f.ready.max(opens.saturating_add(250));
                }
            }
        }
        fight.save(self);
        self.push_event(
            "spot_pvp",
            format!(
                "{} vs {}",
                self.bots[self.by_id[&pair[0]]].name, self.bots[self.by_id[&pair[1]]].name
            ),
            now,
            3,
        );
        self.contests.bouts.push(fight);
        self.work.feud_starts += 1;
        true
    }

    pub(in crate::game_server::bots::living_world) fn restore_contests(&mut self, now: i64) {
        let mut recovered = HashSet::new();
        for i in 0..self.bots.len() {
            let Some(record) = self.bots[i].extra_stats.get("nativeEncounter") else {
                continue;
            };
            let Ok(mut e) = serde_json::from_value::<Encounter>(record.clone()) else {
                continue;
            };
            let rewind = e.last.saturating_sub(now).max(0);
            e.started = e.started.saturating_sub(rewind);
            e.expires = e.expires.saturating_sub(rewind);
            e.last = e.last.saturating_sub(rewind);
            if e.expires <= now
                || e.expires > e.started.saturating_add(60000)
                || e.actions >= rules::COLD_PVP_MAX_ACTIONS
                || e.roster.len() > 18
                || e.roster.len() < 2
                || self.bots[i].id != e.principals[0]
                || e.principals[0] == e.principals[1]
                || e.principals
                    .iter()
                    .enumerate()
                    .any(|(s, id)| !e.roster.iter().any(|f| f.id == *id && f.side == s as u32))
            {
                continue;
            }
            let mut ids = HashSet::new();
            if e.roster.iter().any(|f| {
                !ids.insert(f.id)
                    || recovered.contains(&f.id)
                    || f.side > 1
                    || self.by_id.get(&f.id).is_none_or(|&slot| {
                        let b = &self.bots[slot];
                        b.activity != "pvp"
                            || b.dead
                            || b.extra_stats
                                .get("nativeEncounterId")
                                .and_then(Value::as_u64)
                                != Some(e.id)
                    })
            }) {
                continue;
            }
            for f in &mut e.roster {
                f.ready = f.ready.saturating_sub(rewind);
                f.last_at = f.last_at.saturating_sub(rewind);
                recovered.insert(f.id);
            }
            e.save(self);
            self.contests.bouts.push(e);
            self.work.feud_restores += 1;
        }
        for b in &mut self.bots {
            if !recovered.contains(&b.id)
                && (b.activity == "pvp" || b.extra_stats.contains_key("nativeEncounterId"))
            {
                release(b, now)
            }
        }
    }

    pub(super) fn advance_bouts(&mut self, w: &LoadedWorldData, cfg: &SimulationConfig, now: i64) {
        if self.contests.bouts.is_empty() {
            return;
        }
        let mut active = std::mem::take(&mut self.contests.bouts);
        active.retain_mut(|e| {
            if let Some(reason) = e.step(self, w, now, cfg) {
                if e.actions > 0 && cfg.bot_population.knowledge_errors_enabled {
                    let key = format!("field:{}", e.id);
                    for f in &e.roster {
                        if let Some(&i) = self.by_id.get(&f.id)
                            && self.bots[i]
                                .extra_stats
                                .get("nativeEncounterId")
                                .and_then(Value::as_u64)
                                == Some(e.id)
                        {
                            self.bots[i].learn_episode(&key);
                        }
                    }
                }
                e.end(self, reason, now);
                false
            } else {
                true
            }
        });
        self.contests.bouts = active;
    }
}

fn release(b: &mut BotState, now: i64) {
    b.extra_stats.remove("nativeEncounterId");
    b.extra_stats.remove("nativeEncounter");
    b.extra_stats.insert(
        "nativeConflictUntil".into(),
        json!(now + contest::WAIT_MS as i64),
    );
    if b.activity == "pvp" {
        let next = if b.dead { "dead" } else { "hunting" };
        next.clone_into(&mut b.activity);
        b.activity_started_ms = now;
        reset_bot_resolve_window(b, now);
        b.next_resolve_ms = now + 1000;
    }
}

impl Encounter {
    fn save(&self, l: &mut LivingWorld) {
        let owner = l.by_id[&self.principals[0]];
        l.bots[owner]
            .extra_stats
            .insert("nativeEncounter".into(), json!(self));
        for actor in &self.roster {
            let i = l.by_id[&actor.id];
            l.bots[i].set_cp(actor.cp, self.last);
            l.link_snapshot(actor.id);
        }
    }

    fn end(&self, l: &mut LivingWorld, reason: &str, now: i64) {
        *l.work.feud_end_reasons.entry(reason.into()).or_default() += 1;
        if reason == "retreated" {
            l.work.feud_retreats += 1;
        }
        for f in &self.roster {
            l.contests.routes.remove(&f.id);
            let Some(&slot) = l.by_id.get(&f.id) else {
                continue;
            };
            let b = &mut l.bots[slot];
            if b.extra_stats
                .get("nativeEncounterId")
                .and_then(Value::as_u64)
                != Some(self.id)
            {
                continue;
            }
            if !b.dead {
                let cp = l.bot_visibility.tracked_cp(f.id).map_or(f.cp, |v| v.0);
                b.set_cp(cp, now);
                if f.ready > now {
                    b.buffs
                        .reserve(recovery::ACTION_LOCK, now as u64, (f.ready - now) as u64)
                }
            }
            release(b, now);
            l.link_snapshot(f.id);
        }
    }

    fn step(
        &mut self,
        l: &mut LivingWorld,
        w: &LoadedWorldData,
        now: i64,
        cfg: &SimulationConfig,
    ) -> Option<&'static str> {
        if now >= self.expires {
            return Some("deadline");
        }
        if self.actions >= rules::COLD_PVP_MAX_ACTIONS {
            return Some("budget");
        }
        if now <= self.last {
            return None;
        }
        for f in &mut self.roster {
            let Some(&slot) = l.by_id.get(&f.id) else {
                return Some("gone");
            };
            let b = &l.bots[slot];
            if b.dead
                || b.activity != "pvp"
                || b.profile.is_none()
                || b.observing_raid.is_some()
                || l.bot_visibility.is_retaliating(b.id)
                || w.zones
                    .is_in_peace_zone(b.loc_x as f64, b.loc_y as f64, Some(b.loc_z))
            {
                return Some("interrupted");
            }
            if let Some((cp, _)) = l.bot_visibility.tracked_cp(f.id) {
                f.cp = cp
            }
        }
        if self.roster.iter().all(|f| f.ready > now) {
            return None;
        }
        let sides = [0, 1].map(|side| {
            self.roster
                .iter()
                .filter(|f| f.side == side)
                .map(|f| l.bots[l.by_id[&f.id]].clan_id)
                .collect::<Vec<_>>()
        });
        if sides[0].iter().any(|a| *a != 0 && sides[1].contains(a)) {
            return Some("same clan");
        }
        if self.war
            && !l.mutual(
                l.bots[l.by_id[&self.principals[0]]].clan_id,
                l.bots[l.by_id[&self.principals[1]]].clan_id,
            )
        {
            return Some("truce");
        }
        let start = self.last.max(now - 1000);
        let mut rng = FastRng::resume(self.rng);
        let mut hit = false;
        let mut turns = Vec::with_capacity(self.roster.len());
        let mut last_hit = 0;
        for _ in 0..(self.roster.len() * 4).min(64) {
            if self.roster.iter().all(|f| f.ready > now) {
                break;
            }
            turns.clear();
            turns.extend(self.roster.iter().map(|f| {
                let b = &l.bots[l.by_id[&f.id]];
                rules::PvpTurnFighter {
                    id: f.id as f64,
                    side: f.side,
                    hp: b.hp,
                    max_hp: b.max_hp,
                    ready_at: (f.ready - start).max(0) as f64,
                    caution: f.caution,
                }
            }));
            let choice = rules::cold_pvp_pick_turn(
                &turns,
                self.actions,
                rules::COLD_PVP_MAX_ACTIONS,
                (now - start) as f64,
                start as f64,
                true,
                self.actions > 0,
                self.expires as f64,
                self.principals[0] as f64,
                self.principals[1] as f64,
                None,
                cfg.bot_population.pvp_aggression,
            );
            let (from, to) = match choice {
                rules::PvpTurnOutcome::Stop { outcome, .. } => return Some(outcome),
                rules::PvpTurnOutcome::Act {
                    attacker_idx,
                    target_idx,
                    ..
                } => (attacker_idx as usize, target_idx as usize),
            };
            let at = self.roster[from].ready.max(start);
            self.actions += 1;
            l.work.feud_actions += 1;
            if self.act(l, w, cfg, from, to, at, &mut rng) {
                if self.roster.iter().any(|f| l.bots[l.by_id[&f.id]].dead) {
                    return Some("casualty");
                }
                last_hit = at;
                hit = true;
            }
        }
        if hit && self.extensions < 2 && last_hit >= self.expires - 5000 {
            self.expires = (self.expires + 15000).min(self.started + 60000);
            self.extensions += 1;
            l.work.feud_extensions += 1;
        }
        self.rng = rng.checkpoint();
        self.last = now;
        self.save(l);
        None
    }
}

#[cfg(test)]
mod tests;
