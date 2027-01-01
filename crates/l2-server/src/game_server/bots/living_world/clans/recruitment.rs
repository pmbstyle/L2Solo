//! Bounded ClanSimulationService intake. Rank a window of candidates once.
//! Existing clans get first refusal. Only an eligible leader can reserve a
//! quorum, and subsequent offers see the roles and seats already claimed.
use super::*;
use crate::{
    config::ClanSimulationConfig as Config, data_loader::parent_profession_class,
    persistence::bot_clans::Intake,
};
use l2_bot_ops_core::bot_roles::is_spoiler;
use l2_clan_core::{rules::member_limit, simulation as rules};
use std::cmp::Reverse;

type Key = (Reverse<i32>, i64);
#[derive(Default)]
pub(super) struct Search {
    population: usize,
    share: f64,
    cutoffs: HashMap<String, Option<f64>>,
    after: Option<Key>,
}

fn ordinary(b: &BotState) -> bool {
    (b.account.starts_with("bot_pop_")
        || b.account.starts_with("bot_scale_")
        || b.extra_stats.get("generatedCold").and_then(Value::as_bool) == Some(true))
        && !b.account.starts_with("bot_craft_")
        && !b.extra_stats.contains_key("craftShop")
        && !b.extra_stats.contains_key("craftStationId")
}
pub(super) fn role(b: &BotState) -> &str {
    if is_spoiler(&ActorRoleInput {
        class_id: Some(b.class_id.into()),
        level: Some(b.level.into()),
        bot_character_id: Some(b.id),
    }) {
        "spoiler"
    } else {
        &b.role
    }
}
fn bit(b: &BotState) -> u8 {
    rules::ROSTER_ROLES
        .iter()
        .position(|&r| r == role(b))
        .map_or(0, |i| 1 << i)
}
fn key(b: &BotState) -> Key {
    (Reverse(b.level), b.id)
}

impl Search {
    fn thresholds(&mut self, bots: &[BotState], share: f64) {
        if self.population == bots.len() && self.share == share {
            return;
        }
        self.population = bots.len();
        self.share = share;
        let records: Vec<_> = bots
            .iter()
            .filter_map(|b| b.persona)
            .map(|p| {
                (
                    p.drive.to_string(),
                    p.traits.assertiveness,
                    p.traits.sociability,
                )
            })
            .collect();
        self.cutoffs = rules::founder_thresholds(&records, share)
            .into_iter()
            .collect();
    }
    fn leader(&self, b: &BotState, cfg: &Config, available: usize) -> bool {
        let Some(p) = b.persona else {
            return false;
        };
        rules::founder_eligibility(
            false,
            b.level as f64,
            b.clan_id as f64,
            parent_profession_class(b.class_id).is_some(),
            p.traits.assertiveness,
            p.traits.sociability,
            self.cutoffs.get(p.drive).copied().flatten(),
            b.history.total_runs() as f64,
            available as f64,
            cfg.founder_min_level as f64,
            cfg.founder_min_party_history as f64,
            cfg.founder_quorum.max(2) as f64,
        )
        .ok
    }

    fn window(&mut self, bots: &[BotState], limit: usize, share: f64) -> (Vec<usize>, usize) {
        let mut population = 0;
        let mut enrolled = 0;
        let mut eligible = Vec::new();
        for (i, b) in bots.iter().enumerate() {
            if !ordinary(b) {
                continue;
            }
            population += 1;
            if b.clan_id != 0 {
                enrolled += 1;
                continue;
            }
            if !is_seated_bot(b)
                && !matches!(b.activity.as_str(), "party_companion" | "siege" | "raid" | "olympiad")
            {
                eligible.push(i);
            }
        }
        let space =
            (rules::max_bot_members(population as f64, share) as usize).saturating_sub(enrolled);
        if space == 0 || eligible.is_empty() {
            return (vec![], 0);
        }
        // An exclusive cursor keeps the batch moving through level ties
        // even when successful joins have removed earlier candidates.
        let rank = |&i: &usize| {
            let k = key(&bots[i]);
            (self.after.is_some_and(|a| k <= a), k)
        };
        if eligible.len() > limit {
            eligible.select_nth_unstable_by_key(limit, rank);
            eligible.truncate(limit);
        }
        eligible.sort_unstable_by_key(rank);
        self.after = eligible.last().map(|&i| key(&bots[i]));
        (eligible, space)
    }
}

struct Slots {
    level: i32,
    ids: Vec<i64>,
    roles: u8,
}

impl Slots {
    fn add(&mut self, b: &BotState) {
        self.roles |= bit(b);
        self.ids.push(b.id);
    }
    fn open(&self) -> bool {
        self.ids.len() < (member_limit(self.level as f64) as usize)
    }
    fn suitability(&self, b: &BotState, now: i64, threshold: f64) -> rules::ClanSuitabilityResult {
        let need = bit(b);
        let affinity = b
            .relations
            .as_ref()
            .map_or(0., |r| r.clan_affinity(&self.ids, now));
        rules::clan_suitability(
            self.level.into(),
            self.ids.len() as f64,
            need != 0 && self.roles & need == 0,
            None,
            None,
            None,
            b.history.total_runs() as f64,
            affinity,
            b.persona.map_or(0., |p| p.traits.commitment),
            rules::default_role_weight(role(b)),
            self.open(),
            threshold,
        )
    }
}

impl LivingWorld {
    fn intake(&mut self, cfg: &Config, now: i64) -> Vec<Intake> {
        let mut can_found = self.clans.len() < cfg.max_bot_clans as usize;
        let quorum = cfg.founder_quorum.max(2) as usize;
        can_found &= quorum <= member_limit(0.) as usize;
        let mut clans: Vec<_> = self
            .clans
            .iter()
            .filter(|c| c.members.len() < (member_limit(c.level as f64) as usize))
            .map(|c| {
                let roles = c
                    .members
                    .iter()
                    .filter_map(|id| self.by_id.get(id))
                    .fold(0, |r, &i| r | bit(&self.bots[i]));
                (
                    c.account(),
                    Slots {
                        level: c.level,
                        ids: c.members.clone(),
                        roles,
                    },
                )
            })
            .collect();
        if !can_found && clans.is_empty() {
            return vec![];
        }
        let search = &mut self.finance.founders;
        let (pool, mut left) = search.window(
            &self.bots,
            cfg.resolve_batch_size.clamp(1, 2000) as usize,
            cfg.max_bot_member_share,
        );
        if pool.is_empty() {
            return vec![];
        }
        if can_found {
            search.thresholds(&self.bots, cfg.founder_top_share);
        }
        let mut reserved = HashSet::new();
        let mut groups: Vec<Intake> = Vec::new();
        let mut new_count = 0;
        for &slot in &pool {
            if left == 0 {
                break;
            }
            let b = &self.bots[slot];
            if reserved.contains(&b.id) {
                continue;
            }
            self.work.clan_candidates += 1;
            let best = clans
                .iter()
                .enumerate()
                .filter(|(_, (_, seats))| seats.open())
                .filter_map(|(i, (o, seats))| {
                    let suit = seats.suitability(b, now, cfg.existing_clan_suitability_threshold);
                    suit.ok.then_some((i, suit.score, o.clan))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.2.cmp(&a.2)));
            if let Some((i, _, _)) = best {
                let (o, seats) = &mut clans[i];
                if let Some(g) = groups
                    .iter_mut()
                    .find(|g| g.existing.is_some_and(|v| v.clan == o.clan))
                {
                    g.members.push(b.id);
                } else {
                    groups.push(Intake {
                        existing: Some(*o),
                        members: vec![b.id],
                    });
                }
                seats.add(b);
                reserved.insert(b.id);
                left -= 1;
                continue;
            }
            if !can_found
                || left < quorum
                || new_count >= 2
                || self.clans.len() + new_count >= cfg.max_bot_clans as usize
                || !search.leader(b, cfg, pool.len() - reserved.len())
            {
                continue;
            }
            let mut roster = Slots {
                level: 0,
                roles: bit(b),
                ids: vec![b.id],
            };
            while roster.ids.len() < quorum {
                let next = pool
                    .iter()
                    .map(|&j| &self.bots[j])
                    .filter(|other| {
                        !reserved.contains(&other.id) && !roster.ids.contains(&other.id)
                    })
                    .map(|other| {
                        let suitability = roster.suitability(other, now, 0.);
                        let score = suitability.score
                            + if suitability.role_need { 2. } else { 0. }
                            + other.level as f64 / 10_000.;
                        (other, score)
                    })
                    .max_by(|(a, x), (b, y)| x.total_cmp(y).then_with(|| b.id.cmp(&a.id)));
                let Some((other, _)) = next else {
                    break;
                };
                roster.add(other);
            }
            if roster.ids.len() == quorum {
                reserved.extend(&roster.ids);
                groups.push(Intake {
                    existing: None,
                    members: roster.ids,
                });
                left -= quorum;
                new_count += 1;
            }
        }
        groups
    }

    pub(in crate::game_server::bots::living_world) fn recruit(
        &mut self,
        cfg: &Config,
        store: &Mutex<WorldStore>,
        now: i64,
    ) {
        // Keep the same search cursor until the ordered writer is free.
        // A previous batch may already have claimed candidates in this window.
        self.finish_checkpoint(false);
        self.finance.retry_intake = self.receipt.is_some();
        if self.finance.retry_intake {
            self.work.clan_deferrals += 1;
            return;
        }
        let old = self.finance.founders.after;
        let timer = Instant::now();
        let groups = self.intake(cfg, now);
        self.work.peak_us.recruit_search = self.work.peak_us.recruit_search.max(elapsed_us(timer));
        if groups.is_empty() {
            return;
        }
        if self.persist_tx.is_some() {
            if let Err(err) = self.queue_enrollment(groups, cfg, now) {
                self.finance.founders.after = old;
                self.finance.retry_intake = true;
                self.finance_failure(0, &err);
            }
            return;
        }
        // Synchronous fallback for a headless simulation without workers.
        let Ok(mut db) = store.try_lock() else {
            self.work.clan_deferrals += 1;
            self.finance.founders.after = old;
            self.finance.retry_intake = true;
            return;
        };
        let timer = Instant::now();
        let result = db.recruit_bots(&groups, cfg, now);
        self.work.peak_us.enrollment = self.work.peak_us.enrollment.max(elapsed_us(timer));
        drop(db);
        self.finish_enrollment(groups, result, now);
    }

    pub(in crate::game_server::bots::living_world) fn finish_enrollment(
        &mut self,
        groups: Vec<Intake>,
        result: io::Result<Vec<Option<(i64, String)>>>,
        now: i64,
    ) {
        let results = match result {
            Ok(rows) => rows,
            Err(e) => {
                self.finance_failure(0, &e);
                return;
            }
        };
        for (group, receipt) in groups.into_iter().zip(results) {
            let Some((id, name)) = receipt else {
                self.work.clan_refusals += 1;
                continue;
            };
            for member in &group.members {
                self.set_membership(self.by_id[member], id);
                self.bot_visibility.invalidate_stats(*member);
            }
            self.work.clan_recruits += group.members.len() as u64;
            if group.existing.is_some() {
                self.strategies.wake(id);
                if let Some(c) = self.clans.iter_mut().find(|c| c.id == id) {
                    c.members.extend(group.members);
                }
            } else {
                self.work.clan_foundings += 1;
                self.push_event("clan", format!("Clan {name} founded"), now, 2);
                self.clans.push(SimClan {
                    id,
                    name,
                    level: 0,
                    leader_id: group.members[0],
                    members: group.members,
                    founded_at: now,
                    at_war_with: Vec::new(),
                });
            }
        }
    }
}
