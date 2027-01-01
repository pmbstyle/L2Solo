//! Validate and settle one autonomous loan on the ordered population
//! writer. A player deposit or a production order has a synchronous
//! caller which still needs an immediate warehouse decision.
use super::*;
use crate::persistence::{bot_clans::warehouse::Settlement, bot_storage::Inventory};

pub(in crate::game_server::bots::living_world) struct Order {
    pub(super) owner: Owner,
    pub(super) plan: Plan,
    pub(super) expected: Vec<ItemRecord>,
    pub(super) event: Value,
}

pub(in crate::game_server::bots::living_world) struct Outcome {
    order: Box<Order>,
    result: io::Result<Settlement>,
    elapsed: u64,
}

impl Order {
    pub(super) fn transfer(
        &self,
        db: &mut WorldStore,
        rows: &[BotLifeRow],
        bags: &[Inventory<'_>],
    ) -> io::Result<Settlement> {
        let p = self.plan;
        db.exchange_clan_gear(
            rows,
            bags,
            Exchange {
                clan: self.owner,
                wearer: rows[0].character_id,
                expected: &self.expected,
                stock: p.lot,
                offer: p.offer,
                release: p.release,
                slot: p.slot,
                now: rows[0].updated_at,
            },
        )
    }

    pub(in crate::game_server::bots::living_world) fn execute(
        self: Box<Self>,
        db: &mut WorldStore,
        rows: &[BotLifeRow],
        bags: &[Inventory<'_>],
    ) -> Outcome {
        let timer = Instant::now();
        let result = self.transfer(db, rows, bags);
        Outcome {
            order: self,
            result,
            elapsed: elapsed_us(timer),
        }
    }

    pub(super) fn publish(self, l: &mut LivingWorld, result: &Settlement) {
        let Order {
            owner,
            plan: p,
            event,
            ..
        } = self;
        l.bots[p.wearer]
            .extra_stats
            .insert("lastClanWarehouseTransfer".into(), event);
        if let Some(o) = p.offer {
            let giver = &mut l.bots[l.by_id[&o.giver]];
            giver.adena = giver.adena.saturating_add(result.paid);
            l.work.clan_gear_offered += 1;
            l.work.clan_gear_paid += result.paid as u64;
        }
        l.work.clan_gear_returns += result.returns as u64;
        l.work.clan_gear_exchanges += 1;
        if matches!(p.slot, 7 | 14) {
            l.wake_clan_supplies();
        }
        l.receipt(owner.clan, p);
        l.strategies.wake(owner.clan);
    }
}

impl Outcome {
    pub(in crate::game_server::bots::living_world) fn finish(
        self,
        l: &mut LivingWorld,
    ) -> Option<Vec<(i64, ItemRecord)>> {
        let peak = &mut l.work.peak_us;
        peak.clan_gear_worker_write = peak.clan_gear_worker_write.max(self.elapsed);
        match self.result {
            Ok(s) => {
                self.order.publish(l, &s);
                Some(s.items)
            }
            Err(err) => {
                l.finance_failure(self.order.owner.clan, &err);
                None
            }
        }
    }
}
