//! One small batch shares the ordered population writer with inventory
//! deltas. Prepare on the simulation thread, validate objects and settle in
//! SQLite, then publish only the owners whose commit actually succeeded.
use super::*;
use crate::game_server::enchant::{EnchantExecOutcome, EnchantPlan, PreparedEnchant};
use crate::game_server::perf::elapsed_us;
use crate::persistence::reviewed_equipment;
use std::{io, time::Instant};

pub(in crate::game_server::bots::living_world) struct Order {
    pub(in crate::game_server::bots::living_world) owner: i64,
    operation: Operation,
}

enum Operation {
    Wear {
        changes: Vec<EquipStateChange>,
        reviewed: Vec<ItemRecord>,
    },
    Enchant {
        step: PreparedEnchant,
        safe: bool,
        insured: bool,
    },
}

pub(in crate::game_server::bots::living_world) struct Outcomes {
    rows: Vec<(i64, io::Result<Change>)>,
    elapsed: u64,
}

enum Change {
    Worn(Vec<EquipStateChange>),
    Enchanted {
        outcome: EnchantExecOutcome,
        safe: bool,
        insured: bool,
    },
}

impl Order {
    pub(in crate::game_server::bots::living_world::economy) fn equip(
        owner: i64,
        items: &[ItemRecord],
        changes: Vec<EquipStateChange>,
    ) -> Self {
        let reviewed = reviewed_equipment(items, &changes);
        Self {
            owner,
            operation: Operation::Wear { changes, reviewed },
        }
    }

    pub(super) fn enchant(
        owner: i64,
        p: EnchantPlan<'_>,
        w: &LoadedWorldData,
        now: i64,
    ) -> io::Result<Self> {
        let safe = p.is_safe;
        let insured = p.fallback.is_some();
        // Use the decision clock, never worker scheduling or the retry delay.
        let roll = hash64(
            (now as u64).rotate_left(23)
                ^ (owner as u64).rotate_left(11)
                ^ (p.scroll.id as u64).rotate_left(39)
                ^ p.target.id as u64,
        );
        let step = p.prepare(w, (roll >> 11) as f64 / (1_u64 << 53) as f64)?;
        Ok(Self {
            owner,
            operation: Operation::Enchant {
                step,
                safe,
                insured,
            },
        })
    }

    fn commit(self, db: &mut WorldStore) -> io::Result<Change> {
        match self.operation {
            Operation::Wear { changes, reviewed } => {
                db.apply_reviewed_equip_changes(self.owner, &changes, &reviewed)?;
                Ok(Change::Worn(changes))
            }
            Operation::Enchant {
                step,
                safe,
                insured,
            } => {
                let outcome = step.commit(db, self.owner)?;
                Ok(Change::Enchanted {
                    outcome,
                    safe,
                    insured,
                })
            }
        }
    }

    #[cfg(test)]
    pub(super) fn test_commit(self, db: &mut WorldStore, work: &mut BotWork) -> io::Result<()> {
        self.commit(db)?.record(work);
        Ok(())
    }
}

impl Change {
    fn record(&self, work: &mut BotWork) {
        match self {
            Change::Worn(_) => work.gear_upgrades += 1,
            Change::Enchanted {
                outcome,
                safe,
                insured,
            } => match outcome {
                EnchantExecOutcome::Success { .. } if *safe => work.safe_enchants += 1,
                EnchantExecOutcome::Success { .. } => work.over_enchants += 1,
                EnchantExecOutcome::BlessedFail => work.enchant_resets += 1,
                EnchantExecOutcome::Break { .. } => {
                    work.enchant_breaks += 1;
                    work.enchant_replacements += u64::from(*insured);
                }
            },
        }
    }
}

impl Outcomes {
    pub(in crate::game_server::bots::living_world) fn apply(
        orders: Vec<Order>,
        db: &mut WorldStore,
    ) -> Self {
        let start = Instant::now();
        let rows = orders
            .into_iter()
            .map(|order| {
                let id = order.owner;
                let result = order.commit(db);
                if result.is_err() {
                    // A stale object must not be retried from the same image.
                    db.invalidate_combat_kit(id);
                }
                (id, result)
            })
            .collect();
        Self {
            rows,
            elapsed: elapsed_us(start),
        }
    }

    pub(in crate::game_server::bots::living_world) fn finish(
        self,
        l: &mut LivingWorld,
        worker: bool,
    ) -> u64 {
        let peak = &mut l.work.peak_us;
        if worker {
            peak.kit_worker_write = peak.kit_worker_write.max(self.elapsed);
            l.work.kit_write_batches += 1;
        } else {
            peak.kit_write = peak.kit_write.max(self.elapsed);
        }
        for (id, result) in self.rows {
            match result {
                Ok(change) => {
                    change.record(&mut l.work);
                    if let Some(&i) = l.by_id.get(&id) {
                        let worn = if let Change::Worn(plan) = &change {
                            plan.as_slice()
                        } else {
                            &[]
                        };
                        l.finish_equipment(i, worn);
                    }
                }
                Err(err) => {
                    l.work.improvement_failures += 1;
                    eprintln!("[living-world] bot {id} kit transaction: {err}");
                }
            }
        }
        self.elapsed
    }
}
