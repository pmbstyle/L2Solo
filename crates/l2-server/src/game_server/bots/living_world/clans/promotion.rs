//! The world chooses candidates. The ordered writer rechecks actual clan
//! ownership, proof, unreserved warehouse balances and quest state. Never
//! debit SP or publish a level before SQLite has accepted the transaction.
use super::*;
use crate::persistence::{bot_clans::Promotion, bot_storage::Inventory};

struct Trial {
    eligible: Vec<i64>,
    epoch: String,
}

enum Kind {
    Deposit,
    Level {
        carried: Option<u32>,
        trial: Option<Trial>,
    },
}

pub(in crate::game_server::bots::living_world) struct Order {
    owner: Owner,
    kind: Kind,
}

enum Applied {
    Mark(Vec<(i64, ItemRecord)>),
    Level(Promotion, bool),
}

pub(in crate::game_server::bots::living_world) struct Outcome {
    owner: Owner,
    actor: i64,
    sp: i64,
    now: i64,
    elapsed: u64,
    result: io::Result<Option<Applied>>,
}

impl Order {
    fn commit(
        &self,
        db: &mut WorldStore,
        row: &BotLifeRow,
        changes: &[Inventory<'_>],
    ) -> io::Result<Option<Applied>> {
        let now = row.updated_at;
        match &self.kind {
            Kind::Deposit => Ok(db
                .bank_blood_mark(self.owner, row, &changes[0], now)?
                .map(Applied::Mark)),
            Kind::Level { carried, trial } => {
                if let Some(p) = db.promote_bot_clan(self.owner, row, changes, *carried, now)? {
                    return Ok(Some(Applied::Level(p, false)));
                }
                let Some(t) = trial else { return Ok(None) };
                Ok(db
                    .trial_for_clan(self.owner, row, &changes[0], &t.eligible, &t.epoch, now)?
                    .map(|p| Applied::Level(p, true)))
            }
        }
    }

    pub(in crate::game_server::bots::living_world) fn execute(
        self,
        db: &mut WorldStore,
        row: &BotLifeRow,
        changes: &[Inventory<'_>],
    ) -> Outcome {
        let start = Instant::now();
        let result = self.commit(db, row, changes);
        Outcome {
            owner: self.owner,
            actor: row.character_id,
            sp: row.sp,
            now: row.updated_at,
            elapsed: elapsed_us(start),
            result,
        }
    }
}

impl LivingWorld {
    fn publish_level(&mut self, owner: Owner, sp_before: i64, p: Promotion, trial: bool, now: i64) {
        let leader = &mut self.bots[self.by_id[&owner.leader]];
        // SP earned while the write ran belongs to the next snapshot.
        leader.sp = leader
            .sp
            .saturating_sub(sp_before.saturating_sub(p.sp))
            .max(0);
        let Some(c) = self.clans.iter_mut().find(|c| c.id == owner.clan) else {
            return;
        };
        c.level = c.level.max(p.level);
        let event = format!("Clan {} leveled up to {}", c.name, c.level);
        self.strategies.wake(c.id);
        self.work.alliance_trials += u64::from(trial);
        self.work.clan_promotions += 1;
        self.work.clan_proofs += u64::from(
            !trial && clan_level_requirement(owner.level).is_some_and(|r| r.item_id.is_some()),
        );
        self.push_event("clan", event, now, 2);
    }

    fn proof_committed(&mut self, id: i64, item: u32) {
        let b = &mut self.bots[self.by_id[&id]];
        let mut paid = Bag::default();
        if paid.spend(b, item, 1) {
            b.apply_debits(&paid);
        } else {
            // Losing the local view of an object never grants a second one.
            self.kit_reload.push(id);
        }
    }

    fn prepare_trial(&mut self, index: usize) -> Trial {
        use l2_clan_core::clan_rules_ext::ALLIANCE_BOT_LEVEL;
        let clan = &self.clans[index];
        let mut eligible: Vec<_> = clan
            .members
            .iter()
            .filter_map(|id| {
                let b = &self.bots[*self.by_id.get(id)?];
                (b.clan_id == clan.id
                    && b.level >= ALLIANCE_BOT_LEVEL as i32
                    && b.account.starts_with("bot_"))
                .then_some(*id)
            })
            .collect();
        if !eligible.contains(&clan.leader_id) {
            eligible.clear();
        }
        let epoch = self.finance.trial_epoch.get_or_insert_with(|| {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            format!("{}:{}", std::process::id(), stamp.as_nanos())
        });
        Trial {
            eligible,
            epoch: epoch.clone(),
        }
    }

    /// Only a cold, unbooked member can bank a tradable Blood Mark.
    /// The leader's two quest proofs are personal.
    fn mark_donor(&self, c: &SimClan) -> Option<usize> {
        if c.level != 2
            || self
                .by_id
                .get(&c.leader_id)
                .is_some_and(|&i| self.bots[i].spare(1419) > 0)
        {
            return None;
        }
        c.members
            .iter()
            .filter(|&&id| id != c.leader_id)
            .find_map(|&id| {
                let &slot = self.by_id.get(&id)?;
                let b = &self.bots[slot];
                (b.clan_id == c.id
                    && b.phase == "cold"
                    && !b.dead
                    && b.errand.is_none()
                    && b.activity == "hunting"
                    && b.observing_raid.is_none()
                    && (b.party_id.is_none() || self.hunting_party(id).is_some())
                    && self.owns_balances(b)
                    && !self.changing_kit(id)
                    && !self.is_trading(id)
                    && b.spare(1419) > 0)
                    .then_some(slot)
            })
    }

    pub(super) fn promote_clan(
        &mut self,
        db: &mut WorldStore,
        index: usize,
        now: i64,
    ) -> io::Result<bool> {
        let c = &self.clans[index];
        let owner = c.account();
        if c.level < 4 && !self.strategies.allows(c.id, "level") {
            return Ok(false);
        }
        // The Q503 manager is a synchronous interaction. An autonomous
        // review may queue the same transaction only outside that dialogue.
        let queued = self.persist_tx.is_some() && owner.level < 4;
        if let Some(donor) = self.mark_donor(c)
            && !db.bot_clan_has_proof(owner.clan, 1419)?
        {
            let b = &self.bots[donor];
            let row = bot_life_row(b, now);
            let offer = Order {
                owner,
                kind: Kind::Deposit,
            };
            if queued {
                self.queue_promotion(row, offer)?;
                return Ok(false);
            }
            if let Some(Applied::Mark(items)) = offer.commit(db, &row, &[b.bag.changes(b.id)])? {
                self.accept_clan_batch(&[row], items);
                self.proof_committed(self.bots[donor].id, 1419);
                self.work.clan_marks_deposited += 1;
            }
        }
        let Some(req) = clan_level_requirement(owner.level) else {
            return Ok(false);
        };
        let Some(&slot) = self.by_id.get(&owner.leader) else {
            return Ok(false);
        };
        let leader = &self.bots[slot];
        if leader.clan_id != owner.clan
            || (leader.sp < req.sp && owner.level != 3)
            || !self.owns_balances(leader)
            || self.changing_kit(leader.id)
            || self.is_trading(leader.id)
            || (owner.level == 4 && leader.ambition.as_ref().is_some_and(|q| !q.at_manager))
        {
            return Ok(false);
        }
        let carried = req.item_id.filter(|&id| leader.spare(id) > 0);
        if owner.level != 3
            && carried.is_none()
            && let Some(id) = req.item_id
            && !db.bot_clan_has_proof(owner.clan, id)?
        {
            return Ok(false);
        }
        let trial = (owner.level == 3 && carried.is_none()).then(|| self.prepare_trial(index));
        if queued && !db.may_advance_bot_clan(owner, trial.as_ref().map(|t| t.eligible.len()))? {
            return Ok(false);
        }
        let order = Order {
            owner,
            kind: Kind::Level { carried, trial },
        };
        let b = &self.bots[slot];
        let row = bot_life_row(b, now);
        if queued {
            self.queue_promotion(row, order)?;
            return Ok(false);
        }
        let Some(Applied::Level(mut p, trial)) = order.commit(db, &row, &[b.bag.changes(b.id)])?
        else {
            return Ok(false);
        };
        let before = row.sp;
        self.accept_clan_batch(&[row], std::mem::take(&mut p.items));
        if let Some(id) = p.proof {
            self.proof_committed(owner.leader, id);
        }
        self.publish_level(owner, before, p, trial, now);
        Ok(true)
    }
}

impl Outcome {
    pub(in crate::game_server::bots::living_world) fn finish(
        self,
        l: &mut LivingWorld,
        bags: Vec<(i64, Bag)>,
    ) {
        let peak = &mut l.work.peak_us;
        peak.promotion_worker_write = peak.promotion_worker_write.max(self.elapsed);
        let id = self.owner.clan;
        match self.result {
            Err(err) => l.finance_failure(id, &err),
            Ok(None) => {}
            Ok(Some(Applied::Mark(items))) => {
                l.finish_inventory_batch(items, bags);
                l.proof_committed(self.actor, 1419);
                l.work.clan_marks_deposited += 1;
                if !l.finance.reviews.contains(&id) {
                    l.finance.reviews.push_back(id);
                }
            }
            Ok(Some(Applied::Level(mut p, trial))) => {
                l.finish_inventory_batch(std::mem::take(&mut p.items), bags);
                if let Some(proof) = p.proof {
                    l.proof_committed(self.actor, proof);
                }
                l.publish_level(self.owner, self.sp, p, trial, self.now);
                l.finance.passes.remove(&id);
            }
        }
    }
}
