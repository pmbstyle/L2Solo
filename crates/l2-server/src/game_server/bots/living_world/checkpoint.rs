//! Single-flight rolling checkpoints. Keep one owner of the mutable kit
//! and one ordered writer. A failed transaction leaves its deltas untouched.
use super::clans::promotion;
use super::clans::warehouse::writer as warehouse;
use super::*;
pub(super) mod stats;
pub(super) const ROW_GRAIN: usize = 192;
pub(super) const PARALLEL_ROWS: usize = 2 * ROW_GRAIN;
use crate::game_server::bots::loot::Bag;
use crate::persistence::{ItemRecord, NewSkillSpec};
type Grant = (i64, Arc<[NewSkillSpec]>);
use std::io;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

use crate::config::ClanSimulationConfig;
use crate::persistence::bot_clans::{Dues, Intake, Owner, Transfer};

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub(super) enum RosterWait {
    Training,
    MissingMember,
}

pub(super) struct Pending {
    rx: Receiver<io::Result<Receipt>>,
    kit_owners: Vec<i64>,
    // Only this receipt can release its own reservations.
    reserved: Option<(i64, Vec<(i64, i64)>)>,
}

enum Operation {
    Gear(Vec<economy::KitOrder>),
    Warehouse(Box<warehouse::Order>),
    Promotion(promotion::Order),
    Enrollment {
        groups: Vec<Intake>,
        config: Box<ClanSimulationConfig>,
        now: i64,
    },
    Rolling {
        reports: Vec<ClanReport>,
        market: crate::persistence::bot_market::Batch,
        grants: Vec<Grant>,
        deals: Vec<(i64, u64)>,
    },
    Contributions {
        owner: Owner,
        accounts: Vec<Dues>,
        now: i64,
    },
}

struct Enrollment {
    groups: Vec<Intake>,
    result: io::Result<Vec<Option<(i64, String)>>>,
    now: i64,
    write_us: u64,
}

#[derive(Default)]
pub(super) struct Receipt {
    enrollment: Option<Enrollment>,
    gear: Option<economy::KitOutcomes>,
    kit_prefetch_us: u64,
    warehouse: Option<warehouse::Outcome>,
    promotion: Option<Box<promotion::Outcome>>,
    reports: usize,
    market_revision: u64,
    payments: Vec<Transfer>,
    dues_us: u64,
    bags: Vec<(i64, Bag)>,
    grants: Vec<Grant>,
    deals: Vec<(i64, u64)>,
    added: Vec<(i64, ItemRecord)>,
}

pub(super) struct Batch {
    op: Operation,
    rows: Vec<BotLifeRow>,
    bags: Vec<(i64, Bag)>,
    reply: SyncSender<io::Result<Receipt>>,
}

impl Batch {
    pub fn execute(self, store: &Mutex<WorldStore>) {
        let Self {
            op,
            rows,
            bags,
            reply,
        } = self;
        let Ok(mut store) = store.lock() else {
            let _ = reply.send(Err(io::Error::other("bot store mutex poisoned")));
            return;
        };
        let result = store.on_population_writer(|store| {
            let changes: Vec<_> = bags.iter().map(|(id, bag)| bag.changes(*id)).collect();
            match op {
                Operation::Promotion(order) => Ok(Receipt {
                    promotion: Some(Box::new(order.execute(store, &rows[0], &changes))),
                    bags,
                    ..Default::default()
                }),
                Operation::Warehouse(order) => {
                    let warehouse = order.execute(store, &rows, &changes);
                    let start = std::time::Instant::now();
                    store.prefetch_bot_kits(rows.iter().map(|r| r.character_id));
                    Ok(Receipt {
                        warehouse: Some(warehouse),
                        kit_prefetch_us: crate::game_server::perf::elapsed_us(start),
                        bags,
                        ..Default::default()
                    })
                }
                Operation::Gear(orders) => {
                    let ids: Vec<_> = orders.iter().map(|o| o.owner).collect();
                    let gear = economy::KitOutcomes::apply(orders, store);
                    let start = std::time::Instant::now();
                    store.prefetch_bot_kits(ids);
                    Ok(Receipt {
                        gear: Some(gear),
                        kit_prefetch_us: crate::game_server::perf::elapsed_us(start),
                        ..Default::default()
                    })
                }
                Operation::Enrollment {
                    groups,
                    config,
                    now,
                } => {
                    let timer = std::time::Instant::now();
                    let result = store.recruit_bots(&groups, &config, now);
                    let write_us = crate::game_server::perf::elapsed_us(timer);
                    Ok(Receipt {
                        enrollment: Some(Enrollment {
                            groups,
                            result,
                            now,
                            write_us,
                        }),
                        ..Default::default()
                    })
                }
                Operation::Rolling {
                    reports,
                    market,
                    grants,
                    deals,
                } => store
                    .commit_bot_reports(&rows, &grants, &changes, &reports, &market)
                    .map(|added| Receipt {
                        reports: reports.len(),
                        market_revision: market.revision,
                        bags,
                        added,
                        grants,
                        deals,
                        ..Default::default()
                    }),
                Operation::Contributions {
                    owner,
                    accounts,
                    now,
                } => {
                    let timer = std::time::Instant::now();
                    store
                        .settle_bot_dues(owner, &rows, &changes, &accounts, now)
                        .map(|(added, payments)| Receipt {
                            bags,
                            added,
                            payments,
                            dues_us: crate::game_server::perf::elapsed_us(timer),
                            ..Default::default()
                        })
                }
            }
        });
        let _ = reply.send(result);
    }
}

impl LivingWorld {
    /// The ordered writer can still hold an unequipped object (or a
    /// scroll) which a merchant sees as surplus on this very tick.
    pub(in crate::game_server::bots) fn changing_kit(&self, id: i64) -> bool {
        self.receipt
            .as_ref()
            .is_some_and(|p| p.kit_owners.contains(&id))
            || self.kit_reload.contains(&id)
    }

    pub(super) fn queue_gear(&mut self, orders: Vec<economy::KitOrder>) -> io::Result<()> {
        self.enqueue(Vec::new(), Operation::Gear(orders))
    }

    pub(super) fn queue_promotion(
        &mut self,
        row: BotLifeRow,
        order: promotion::Order,
    ) -> io::Result<()> {
        self.enqueue(vec![row], Operation::Promotion(order))
    }

    pub(super) fn queue_warehouse(
        &mut self,
        rows: Vec<BotLifeRow>,
        order: warehouse::Order,
    ) -> io::Result<()> {
        self.enqueue(rows, Operation::Warehouse(Box::new(order)))
    }

    pub(super) fn queue_enrollment(
        &mut self,
        groups: Vec<Intake>,
        config: &ClanSimulationConfig,
        now: i64,
    ) -> io::Result<()> {
        self.enqueue(
            Vec::new(),
            Operation::Enrollment {
                groups,
                config: Box::new(config.clone()),
                now,
            },
        )
    }

    /// Capture the original wallet in the row. While SQLite determines the
    /// exact target and hourly payment only liquid funds can be spent there.
    /// Ordinary earnings and purchases from the combat reserve keep accruing.
    pub(super) fn queue_dues(
        &mut self,
        owner: Owner,
        accounts: Vec<Dues>,
        rows: Vec<BotLifeRow>,
        now: i64,
    ) -> io::Result<()> {
        self.enqueue(
            rows,
            Operation::Contributions {
                owner,
                accounts,
                now,
            },
        )
    }

    fn enqueue(&mut self, rows: Vec<BotLifeRow>, op: Operation) -> io::Result<()> {
        debug_assert!(self.receipt.is_none());
        // A loan or proof hand-in requires a complete inventory view
        // even for a participant with no pending edits.
        let all_bags = matches!(op, Operation::Warehouse(_) | Operation::Promotion(_));
        let bags = rows
            .iter()
            .filter_map(|row| {
                let bot = &self.bots[*self.by_id.get(&row.character_id)?];
                (all_bags || !bot.bag.is_empty()).then(|| (bot.id, bot.bag.clone()))
            })
            .collect();
        let reserved = match &op {
            Operation::Rolling { .. }
            | Operation::Enrollment { .. }
            | Operation::Gear(_)
            | Operation::Warehouse(_)
            | Operation::Promotion(_) => None,
            Operation::Contributions {
                owner, accounts, ..
            } => Some((
                owner.clan,
                accounts
                    .iter()
                    .zip(&rows)
                    .map(|(a, b)| (a.member, a.free.clamp(0, b.adena.max(0))))
                    .collect::<Vec<_>>(),
            )),
        };
        let (reply, rx) = sync_channel(1);
        let kit_owners = match &op {
            Operation::Gear(orders) => orders.iter().map(|o| o.owner).collect(),
            Operation::Warehouse(_) | Operation::Promotion(_) => {
                rows.iter().map(|row| row.character_id).collect()
            }
            _ => Vec::new(),
        };
        let work = Batch {
            op,
            rows,
            bags,
            reply,
        };
        if self
            .persist_tx
            .as_ref()
            .is_none_or(|tx| tx.send(PersistCmd::Save(work)).is_err())
        {
            self.persist_tx = None;
            self.work.checkpoint_failures += 1;
            return Err(io::Error::other("bot persistence worker stopped"));
        }
        if let Some((_, holds)) = &reserved {
            for &(id, amount) in holds {
                self.bots[self.by_id[&id]].adena -= amount;
            }
        }
        self.receipt = Some(Pending {
            rx,
            reserved,
            kit_owners,
        });
        Ok(())
    }

    /// Any action that changes multiple owners must be persisted as a unit.
    /// A newer action arriving while the previous write runs owns a new version.
    pub(in crate::game_server) fn link_snapshot(&mut self, id: i64) {
        let revision = self.atomic_rows.entry(id).or_default();
        *revision = revision.wrapping_add(1);
    }

    /// Call after acquiring the store. A queued writer may be waiting for
    /// us, in which case the automatic pickup is retried on a later tick.
    pub(in crate::game_server::bots) fn inventory_ready(&mut self) -> bool {
        self.finish_checkpoint(false);
        self.receipt.is_none()
    }

    pub(in crate::game_server::bots) fn finish_checkpoint(&mut self, wait: bool) {
        let Some(Pending { rx, .. }) = &self.receipt else {
            return;
        };
        let completed = if wait {
            rx.recv().ok()
        } else {
            match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => None,
            }
        };
        let pending = self.receipt.take().expect("completed receipt");
        // Also re-read on failure or lost acknowledgement. Never expose a
        // guessed equipment state, even if the SQLite result is unknown.
        // SP and proof changes can be applied from the receipt itself.
        // Losing the receipt still forces the ordinary inventory refresh.
        if !matches!(&completed,Some(Ok(receipt)) if receipt.promotion.is_some()) {
            self.kit_reload.extend(pending.kit_owners);
        }
        if let Some((clan, held)) = pending.reserved {
            for (id, amount) in held {
                let bot = &mut self.bots[self.by_id[&id]];
                bot.adena = bot.adena.saturating_add(amount);
            }
            match completed.as_ref() {
                Some(Ok(_)) => (),
                Some(Err(err)) => {
                    self.retry_dues(clan, err);
                    return;
                }
                None => self.retry_dues(clan, &io::Error::other("bot persistence worker stopped")),
            }
        }
        match completed {
            Some(Ok(Receipt {
                reports,
                market_revision,
                added,
                bags,
                grants,
                deals,
                payments,
                dues_us,
                enrollment,
                gear,
                warehouse,
                promotion,
                kit_prefetch_us,
            })) => {
                self.accept_market_save(market_revision);
                let peaks = &mut self.work.peak_us;
                peaks.kit_prefetch_worker = peaks.kit_prefetch_worker.max(kit_prefetch_us);
                if let Some(decision) = promotion {
                    decision.finish(self, bags);
                    return;
                }
                if let Some(transfer) = warehouse {
                    if let Some(items) = transfer.finish(self) {
                        self.finish_inventory_batch(items, bags);
                    }
                    return;
                }
                if let Some(gear) = gear {
                    gear.finish(self, true);
                    return;
                }
                if let Some(Enrollment {
                    groups,
                    result,
                    now,
                    write_us,
                }) = enrollment
                {
                    self.work.peak_us.enrollment_write =
                        self.work.peak_us.enrollment_write.max(write_us);
                    self.finish_enrollment(groups, result, now);
                    return;
                }
                self.apply_payments(payments);
                self.work.peak_us.dues_write = self.work.peak_us.dues_write.max(dues_us);
                self.work.checkpoint_batches += 1;
                self.clan_reports.drain(..reports);
                for (id, revision) in deals {
                    if self.atomic_rows.get(&id) == Some(&revision) {
                        self.atomic_rows.remove(&id);
                    }
                }
                for (id, plan) in grants {
                    // A second level can arrive during the write. Retain the new
                    // revision even if it happened to unlock the same skills.
                    if self
                        .dirty_training
                        .get(&id)
                        .is_some_and(|new| Arc::ptr_eq(new, &plan))
                    {
                        self.dirty_training.remove(&id);
                    }
                }
                self.finish_inventory_batch(added, bags);
            }
            Some(Err(err)) => {
                self.work.checkpoint_failures += 1;
                eprintln!("[living-world] bot checkpoint rolled back: {err}");
            }
            None => {
                self.work.checkpoint_failures += 1;
                self.persist_tx = None;
                eprintln!("[living-world] persistence worker stopped");
            }
        }
    }

    pub(super) fn finish_inventory_batch(
        &mut self,
        added: Vec<(i64, ItemRecord)>,
        bags: Vec<(i64, Bag)>,
    ) {
        for (id, item) in added {
            if let Some(&slot) = self.by_id.get(&id) {
                self.town_visits.received(id, &item);
                self.bots[slot].apply_receipt(item);
            }
        }
        for (id, committed) in bags {
            if let Some(&slot) = self.by_id.get(&id) {
                self.bots[slot].finish_async_bag(committed);
            }
        }
    }

    /// Complete the bot side of an explicit player trade without holding
    /// the store lock while the writer still needs it. Both the wallet and
    /// previously paid bag edits must be durable before the exchange.
    pub(in crate::game_server) fn prepare_trade(
        &mut self,
        store: &Mutex<WorldStore>,
        id: i64,
        now: i64,
    ) -> Option<i64> {
        self.finish_checkpoint(true);
        self.settle_help();
        let &slot = self.by_id.get(&id)?;
        self.link_snapshot(id);
        if !self.schedule_checkpoint(store, now) {
            return None;
        }
        self.finish_checkpoint(true);
        let b = &self.bots[slot];
        (!self.atomic_rows.contains_key(&id) && b.bag.is_empty()).then_some(b.adena)
    }

    /// Material and turn-based agreements share a cursor and personal loot
    /// receipts. If a rolling window or a training grant touches one
    /// participant, persist the whole group in that transaction. No extra
    /// writes are scheduled per kill.
    pub(super) fn include_loot_rosters(&self, slots: &mut Vec<usize>) -> Result<(), RosterWait> {
        let materials = self.material_index.tracking();
        let mut seen: Option<(Vec<bool>, Vec<bool>)> = None;
        let mut extra = Vec::new();
        for &i in slots.iter() {
            let b = &self.bots[i];
            let Some(&party) = self.party_slots.get(&b.id) else {
                continue;
            };
            let Some(group) = self.parties.get(party) else {
                continue;
            };
            if b.party_id.as_deref() != Some(group.id.as_str())
                || seen.as_ref().is_some_and(|(_, done)| done[party])
                || !(b.rotating_loot() || (materials && b.material_team()))
            {
                continue;
            }
            // Dense indices keep the marks bounded and avoid hashing every
            // periodic row. Allocate only if a shared cursor needs it.
            let (present, done) = seen.get_or_insert_with(|| {
                let mut present = vec![false; self.bots.len()];
                for &slot in slots.iter() {
                    present[slot] = true;
                }
                (present, vec![false; self.parties.len()])
            });
            done[party] = true;
            for id in &group.members {
                if self.pending_training.contains(id) {
                    return Err(RosterWait::Training);
                }
                let Some(&slot) = self.by_id.get(id) else {
                    return Err(RosterWait::MissingMember);
                };
                if !present[slot] {
                    present[slot] = true;
                    extra.push(slot);
                }
            }
        }
        slots.extend(extra);
        Ok(())
    }

    pub(super) fn schedule_checkpoint(&mut self, store: &Mutex<WorldStore>, now: i64) -> bool {
        self.finish_checkpoint(false);
        self.settle_help();
        if self.receipt.is_some() {
            self.work.checkpoint_writer_busy += 1;
            self.work.checkpoint_deferrals += 1;
            return false;
        }
        if !self.pending_training.is_empty()
            && self
                .atomic_rows
                .keys()
                .any(|id| self.pending_training.contains(id))
        {
            self.work.checkpoint_training_wait += 1;
            self.work.checkpoint_deferrals += 1;
            return false;
        }
        let mut cursor = self.persist_cursor;
        // While a regular scan is parked, an urgent grant or player trade
        // must still commit immediately, without consuming the scan cursor.
        let range = if self.pacing.checkpoint_at.is_none()
            && (now >= self.next_persist_ms
                || (self.dirty_training.is_empty() && self.atomic_rows.is_empty()))
        {
            persist_slice(self.bots.len(), &mut cursor)
        } else {
            0..0
        };
        use crate::game_server::perf::elapsed_us;
        let related = std::time::Instant::now();
        let mut slots = self.snapshot_slots(&self.bots, range.clone());
        let periodic = slots.len();
        let mut grants = Vec::with_capacity(self.dirty_training.len());
        for (&id, plan) in &self.dirty_training {
            if self.pending_training.contains(&id) {
                continue;
            }
            let Some(&slot) = self.by_id.get(&id) else {
                continue;
            };
            if !range.contains(&slot) {
                slots.push(slot);
            }
            grants.push((id, Arc::clone(plan)));
        }
        // A rolling window might touch just one side of a trade. Include
        // both participants in the transaction, even across window boundaries.
        let mut deals = Vec::with_capacity(self.atomic_rows.len());
        for (&id, &revision) in &self.atomic_rows {
            let slot = self.by_id[&id];
            let trained =
                self.dirty_training.contains_key(&id) && !self.pending_training.contains(&id);
            if !range.contains(&slot) && !trained {
                slots.push(slot);
            }
            deals.push((id, revision));
        }
        if let Err(reason) = self.include_loot_rosters(&mut slots) {
            match reason {
                RosterWait::Training => self.work.checkpoint_roster_training += 1,
                RosterWait::MissingMember => self.work.checkpoint_missing_member += 1,
            }
            self.work.checkpoint_deferrals += 1;
            return false;
        }
        self.work.peak_us.snapshot_related =
            self.work.peak_us.snapshot_related.max(elapsed_us(related));
        let started = std::time::Instant::now();
        let rows = Self::encode_rows(&self.bots, &slots, now);
        self.work.peak_us.snapshot_encode =
            self.work.peak_us.snapshot_encode.max(elapsed_us(started));
        self.work.snapshot_rows += periodic as u64;
        self.work.snapshot_extra_rows += (rows.len() - periodic) as u64;
        self.persist_cursor = cursor;
        if rows.is_empty() {
            return true;
        }
        if self.persist_tx.is_some() {
            let op = Operation::Rolling {
                reports: self.clan_reports.clone(),
                market: self.market_changes(),
                grants,
                deals,
            };
            return self.enqueue(rows, op).is_ok();
        } else if let Ok(mut st) = store.lock() {
            if let Err(err) = self.commit_snapshot(&mut st, &rows, &grants) {
                self.work.checkpoint_failures += 1;
                eprintln!("[living-world] failed to save bots: {err}");
            } else {
                self.work.checkpoint_batches += 1;
                self.atomic_rows.clear();
                for (id, _) in grants {
                    self.dirty_training.remove(&id);
                }
            }
        }
        true
    }
}
