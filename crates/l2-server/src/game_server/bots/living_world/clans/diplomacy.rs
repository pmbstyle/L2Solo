//! Bounded economic-independent diplomacy. The queue holds clan IDs, never a
//! reference to a roster or authority that may have changed since enqueue.
use super::*;
use crate::config::ClanWarsConfig as Config;
use crate::persistence::bot_clans::diplomacy::{Change, Command, Opponent};
use l2_clan_core::war::{self, WarGrievance};
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::game_server::bots::living_world) struct Diplomacy {
    next: i64,
    pending: VecDeque<i64>,
    // Non-autonomous clans can still include generated characters.
    foreign: HashSet<(i64, i64)>,
    counter: HashMap<i64, (i64, i64)>,
}

struct Assessment {
    id: i64,
    grievance: WarGrievance,
    response: Option<&'static str>,
    can_declare: bool,
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn war_ready(&self, hot: bool) -> bool {
        (self.phase == "cold" || (hot && self.phase == "hot"))
            && self.account.starts_with("bot_")
            && !self.account.starts_with("bot_craft_")
            && matches!(
                self.activity.as_str(),
                "hunting" | "grouped" | "resting" | "party_wait"
            )
            && !self.dead
            && self.hp >= (self.max_hp * 0.7).max(1.)
            && self.mp >= self.max_mp * 0.35
            && self.route.is_empty()
            && self.errand.is_none()
            && self.karma == 0
            && self.afk_shop.is_none()
            && self.merchant_title.is_none()
            && !self.extra_stats.contains_key("pkProfile")
    }
}

impl LivingWorld {
    pub(super) fn counterattack(&self, clan: i64, now: i64) -> Option<i64> {
        self.diplomacy
            .counter
            .get(&clan)
            .filter(|(_, until)| *until > now)
            .map(|(id, _)| *id)
    }

    pub(in crate::game_server) fn project_wars(&mut self, wars: &HashSet<(i64, i64)>) {
        self.diplomacy.foreign.clear();
        for c in &mut self.clans {
            c.at_war_with.clear()
        }
        for &(from, to) in wars {
            if from <= 0 || to <= 0 || from == to {
                continue;
            }
            if let Some(c) = self.clans.iter_mut().find(|c| c.id == from) {
                c.at_war_with.push(to);
            } else {
                self.diplomacy.foreign.insert((from, to));
            }
        }
        for c in &mut self.clans {
            c.at_war_with.sort_unstable()
        }
    }

    pub(in crate::game_server::bots::living_world) fn declared(&self, from: i64, to: i64) -> bool {
        from > 0
            && to > 0
            && from != to
            && (self.diplomacy.foreign.contains(&(from, to))
                || self
                    .clans
                    .iter()
                    .any(|c| c.id == from && c.at_war_with.contains(&to)))
    }

    pub(in crate::game_server) fn next_war_review(
        &mut self,
        cfg: &SimulationConfig,
        now: i64,
    ) -> Option<i64> {
        let d = &mut self.diplomacy;
        if !cfg.bot_population.enabled
            || !cfg.clan_simulation.enabled
            || !cfg.clan_wars.enabled
            || !self.initialized
        {
            d.pending.clear();
            d.counter.clear();
            return None;
        }
        if now >= d.next && d.pending.is_empty() {
            d.next = now.saturating_add(cfg.clan_wars.review_ms);
            d.pending.extend(
                self.clans
                    .iter()
                    .filter(|c| c.level >= 3 || !c.at_war_with.is_empty())
                    .map(|c| c.id),
            );
            d.counter.retain(|_, (_, until)| *until > now);
        }
        d.pending.front().copied()
    }

    pub(in crate::game_server) fn run_war_review(
        &mut self,
        id: i64,
        store: &Mutex<WorldStore>,
        cfg: &Config,
        fighting: bool,
        now: i64,
    ) -> Option<Change> {
        if self.diplomacy.pending.front() != Some(&id) {
            return None;
        }
        let Ok(mut db) = store.try_lock() else {
            self.work.clan_deferrals += 1;
            return None;
        };
        self.diplomacy.pending.pop_front();
        let Some(slot) = self.clans.iter().position(|c| c.id == id) else {
            return None;
        };
        let owner = self.clans[slot].account();
        self.work.war_reviews += 1;
        let result = db
            .war_opponents(id, now, cfg.loss_window_ms, cfg.redeclare_cooldown_ms)
            .and_then(|enemies| {
                let Some(command) = self.propose_war(slot, &enemies, cfg, now) else {
                    return Ok(None);
                };
                if !command.declare && fighting {
                    self.work.clan_deferrals += 1;
                    return Ok(None);
                }
                db.change_bot_war(owner, command, now, cfg.redeclare_cooldown_ms)
            });
        drop(db);
        match result {
            Ok(Some(change)) => {
                let action = if change.command.declare {
                    self.work.war_declarations += 1;
                    "declared war on"
                } else {
                    self.work.war_withdrawals += 1;
                    self.diplomacy.counter.remove(&id);
                    "withdrew its declaration against"
                };
                self.push_event(
                    "clan_war",
                    format!("{} {action} {}", self.clans[slot].name, change.enemy),
                    now,
                    3,
                );
                Some(change)
            }
            Err(err) => {
                self.finance_failure(id, &err);
                None
            }
            Ok(None) => None,
        }
    }

    fn propose_war(
        &mut self,
        slot: usize,
        enemies: &BTreeMap<i64, Opponent>,
        cfg: &Config,
        now: i64,
    ) -> Option<Command> {
        let clan = &self.clans[slot];
        self.diplomacy.counter.remove(&clan.id);
        if enemies.is_empty() {
            return None;
        }
        let leader = &self.bots[*self.by_id.get(&clan.leader_id)?];
        if leader.clan_id != clan.id {
            return None;
        }
        let t = leader.persona.map(|p| p.traits);
        let caution = t.map(|t| t.caution);
        let assertive = t.map(|t| t.assertiveness);
        let commitment = t.map(|t| t.commitment);
        let ambition = t.map(|t| t.ambition);
        let (mut ready, mut cold) = (0usize, 0usize);
        for id in &clan.members {
            let Some(&i) = self.by_id.get(id) else {
                continue;
            };
            let b = &self.bots[i];
            if b.clan_id == clan.id && b.war_ready(true) && !self.services.booked(*id) {
                ready += 1;
                cold += usize::from(b.phase == "cold");
            }
        }
        let mut assessments = Vec::new();
        for (&id, o) in enemies {
            let r = o.relation.as_ref();
            let grievance = war::grievance(
                r.is_some(),
                r.map_or(0., |r| r.at),
                r.map_or(1., |r| r.half_life),
                r.map_or(0., |r| r.trust),
                r.map_or(0., |r| r.hostility),
                r.map_or(0., |r| r.fear),
                r.map_or(0., |r| r.familiarity),
                r.and_then(|r| r.evidence.as_deref()).unwrap_or(&[]),
                caution,
                assertive,
                now as f64,
                cfg.hostility_threshold,
                cfg.min_harm_episodes as f64,
            );
            let response = if o.sent.is_some() || o.received.is_some() {
                war::loss_response(
                    o.losses as f64,
                    o.kills as f64,
                    o.victims as f64,
                    assertive,
                    commitment,
                    ambition,
                    caution,
                    clan.members.len() as f64,
                    ready as f64,
                    o.sent.is_some() && o.received.is_some(),
                )
            } else {
                None
            };
            let can_declare = o.sent.is_none()
                && response != Some("withdraw")
                && o.withdrawn
                    .is_none_or(|at| o.received.is_some_and(|decl| decl > at));
            assessments.push(Assessment {
                id,
                grievance,
                response,
                can_declare,
            });
        }
        assessments.sort_by_key(|a| std::cmp::Reverse(enemies[&a.id].losses));
        for a in &assessments {
            let o = &enemies[&a.id];
            match a.response {
                Some("withdraw") if o.sent.is_some() => {
                    return Some(Command {
                        target: a.id,
                        declare: false,
                        reason: "war_casualties",
                    });
                }
                Some("counterattack") => {
                    self.diplomacy
                        .counter
                        .entry(clan.id)
                        .or_insert((a.id, o.contact.saturating_add(cfg.loss_window_ms)));
                }
                _ => {}
            }
        }
        for a in &assessments {
            let o = &enemies[&a.id];
            if a.can_declare
                && o.received.is_some()
                && war::accepts(
                    assertive,
                    commitment,
                    ambition,
                    caution,
                    cold as f64,
                    self.reported_strength(clan.leader_id, a.id, now, cfg.intel_ttl_ms) as f64,
                    a.grievance.hostility,
                )
            {
                return Some(Command {
                    target: a.id,
                    declare: true,
                    reason: "accept_war",
                });
            }
        }
        assessments.sort_by(|a, b| b.grievance.hostility.total_cmp(&a.grievance.hostility));
        if cold >= cfg.min_members
            && let Some(a) = assessments
                .iter()
                .find(|a| a.can_declare && a.grievance.ready && enemies[&a.id].withdrawn.is_none())
        {
            return Some(Command {
                target: a.id,
                declare: true,
                reason: "repeated_clan_aggression",
            });
        }
        for a in &assessments {
            let o = &enemies[&a.id];
            let Some(since) = o.sent else { continue };
            let last = since.max(o.contact).max(a.grievance.last_harm_at as i64);
            if now.saturating_sub(since) >= cfg.review_ms
                && now.saturating_sub(last) >= cfg.quiet_withdraw_ms
            {
                return Some(Command {
                    target: a.id,
                    declare: false,
                    reason: "conflict_cooled",
                });
            }
        }
        None
    }
}
