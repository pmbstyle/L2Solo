//! Keep a queue of stock, not a second inventory per member. A clan with
//! no usable shots triggers no per-bot searches. Revalidate each withdrawal
//! against the live paperdoll, committed orders and physical stacks.
use super::*;
use crate::persistence::bot_clans::warehouse::supplies::Refill;

#[derive(Default)]
pub(super) struct Supplies {
    stock: VecDeque<(i64, u32, i64)>,
    refresh_at: i64,
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn wake_clan_supplies(&mut self) {
        self.finance.warehouse.supplies.refresh_at = 0;
    }

    fn shot_wearer(&self, w: &LoadedWorldData, clan: i64, id: u32) -> Option<(usize, Refill)> {
        self.chatter
            .members(clan)
            .iter()
            .filter_map(|member| self.by_id.get(member).copied())
            .filter_map(|i| {
                let b = &self.bots[i];
                if !self.free_for_supplies(b, clan) {
                    return None;
                }
                Some((i, b.clan_refill(w, id)?))
            })
            .min_by_key(|(i, line)| (line.held, self.bots[*i].id))
    }

    fn supply_member(
        &mut self,
        db: &mut WorldStore,
        index: usize,
        q: Refill,
        now: i64,
    ) -> io::Result<i64> {
        let b = &self.bots[index];
        let row = bot_life_row(b, now);
        let filled = db.fill_clan_shots(&row, b.bag.changes(b.id), &q)?;
        self.accept_clan_batch(&[row], filled.items);
        // Apply AFTER pending debits. The returned stack includes this
        // window's consumption and must never be decremented twice.
        self.bots[index].apply_receipt(filled.stack);
        self.work.clan_shot_refills += 1;
        self.work.clan_shots += filled.quantity as u64;
        Ok(filled.remaining)
    }

    pub(in crate::game_server::bots::living_world) fn refill_from_clan(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        now: i64,
    ) {
        if self.receipt.is_some() {
            return;
        }
        let timer = Instant::now();
        let q = &mut self.finance.warehouse.supplies;
        if q.stock.is_empty() && now >= q.refresh_at {
            q.refresh_at = now.saturating_add(30_000);
            match db.clan_shot_stocks() {
                Ok(stock) => q.stock = stock.into(),
                Err(err) => {
                    self.finance_failure(0, &err);
                    return;
                }
            }
        }
        for _ in 0..8 {
            let Some((clan, item, free)) = self.finance.warehouse.supplies.stock.pop_front() else {
                break;
            };
            if let Some((slot, mut request)) = self.shot_wearer(w, clan, item) {
                request.requested = request.requested.min(free);
                match self.supply_member(db, slot, request, now) {
                    Ok(left) if left > 0 => self
                        .finance
                        .warehouse
                        .supplies
                        .stock
                        .push_back((clan, item, left)),
                    Ok(_) => {}
                    Err(e) => self.finance_failure(clan, &e),
                }
                break;
            }
            if elapsed_us(timer) > 500 {
                break;
            }
        }
        let peak = &mut self.work.peak_us;
        peak.clan_ammunition = peak.clan_ammunition.max(elapsed_us(timer));
    }
}
