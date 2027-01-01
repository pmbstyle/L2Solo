//! A bounded round-robin over autonomous clans. Inspect cached kits, then
//! atomically settle at most one actual upgrade. Player trades, worker
//! receipts and personal equipment reviews always go first.
use super::*;
mod deliveries;
pub(in crate::game_server) mod deposits;
mod supplies;
pub(in crate::game_server::bots::living_world) mod writer;
use crate::game_server::bots::chatter::adventurer;
use crate::persistence::bot_clans::warehouse::{Exchange, Lot, Offer, Release};

#[derive(Default)]
pub(super) struct Board {
    cursor: usize,
    passes: HashMap<i64, Cursor>,
    trading: HashSet<i64>,
    receipts: Vec<deposits::Receipt>,
    next_deposit: i64,
    yield_exchange: bool,
    gear_window: Option<i64>,
    supplies: supplies::Supplies,
}

#[derive(Default)]
struct Cursor {
    stock_after: i64,
    // One page per clan. The authoritative transaction still checks
    // reservation, identity, amount, orders, wearer and membership.
    stock: Vec<Lot>,
    page_us: Option<u64>,
    next_stock: i64,
    donor: usize,
    next_spares: i64,
    item_after: i64,
}

#[derive(Debug, Clone, Copy)]
struct Plan {
    wearer: usize,
    slot: i32,
    gain: f64,
    lot: Lot,
    offer: Option<Offer>,
    release: Release,
}

impl LivingWorld {
    pub(in crate::game_server) fn protect_trades(&mut self, partners: impl Iterator<Item = i64>) {
        let ids = &mut self.finance.warehouse.trading;
        ids.clear();
        ids.extend(partners);
    }
    pub(in crate::game_server::bots) fn is_trading(&self, id: i64) -> bool {
        self.finance.warehouse.trading.contains(&id)
    }
    pub(super) fn free_for_gear(&self, b: &BotState, clan: i64) -> bool {
        !self.changing_kit(b.id) && self.free_for_supplies(b, clan) && b.clan_kit_ready()
    }

    // A fresh paperdoll is authoritative for supplies even when the bag
    // still contains spare gear waiting for the next upgrade review.
    fn free_for_supplies(&self, b: &BotState, clan: i64) -> bool {
        b.clan_id == clan
            && !b.dead
            && b.hp > 0.
            && adventurer(b)
            && matches!(b.phase.as_str(), "hot" | "cold")
            && matches!(b.activity.as_str(), "hunting" | "resting" | "grouped")
            && !b.clan_duty()
            && !is_seated_bot(b)
            && b.merchant_title.is_none()
            && b.errand.is_none()
            && b.courier.is_none()
            && b.observing_raid.is_none()
            && !self.bot_visibility.is_pve_active(b.id)
            && !self.bot_visibility.is_retaliating(b.id)
            && !self.is_trading(b.id)
            && self.owns_balances(b)
    }

    fn match_item(
        &self,
        w: &LoadedWorldData,
        clan: i64,
        members: &[i64],
        lot: Lot,
        giver: Option<&BotState>,
        now: i64,
    ) -> Option<Plan> {
        let mut best: Option<Plan> = None;
        for id in members {
            let Some(&index) = self.by_id.get(id) else {
                continue;
            };
            let b = &self.bots[index];
            if giver.is_some_and(|g| g.id == b.id) || !self.free_for_gear(b, clan) {
                continue;
            }
            if giver
                .and_then(|g| g.feelings_for(b.id, now))
                .is_some_and(|f| f.hostility >= 10. || f.trust <= -10.)
            {
                continue;
            }
            let Some((slot, gain)) = b.clan_fit(w, lot.id, lot.enchant) else {
                continue;
            };
            if best
                .is_none_or(|p| gain > p.gain || (gain == p.gain && b.id < self.bots[p.wearer].id))
            {
                best = Some(Plan {
                    wearer: index,
                    slot,
                    gain,
                    lot,
                    offer: None,
                    release: Release::Autonomous,
                });
            }
        }
        best
    }

    fn gear_ask(&self, w: &LoadedWorldData, giver: &BotState, p: Plan, now: i64) -> i64 {
        if !self.strategies.allows(giver.clan_id, "equipment")
            || giver
                .feelings_for(self.bots[p.wearer].id, now)
                .is_some_and(|f| f.affinity >= 5. || f.trust >= 5.)
        {
            return 0;
        }
        let Some(wire) = w.item_wire.get(&p.lot.id) else {
            return 0;
        };
        let price = self
            .suppliers
            .nominal_sale_price(giver.id, p.lot.id, wire.price);
        let t = giver.persona.map(|p| p.traits);
        let generous = contribution::asked_share(
            t.map(|t| t.empathy),
            t.map(|t| t.commitment),
            t.map(|t| t.sociability),
        );
        let (_, saving) = self.suppliers.contribution_budget(w, giver);
        let value = (price * 0.25 * if saving { 1. } else { generous }).floor() as i64;
        if value > i64::from(i32::MAX) - giver.adena {
            0
        } else {
            value
        }
    }

    fn review_stock(
        &self,
        w: &LoadedWorldData,
        db: &WorldStore,
        c: &SimClan,
        pass: &mut Cursor,
        now: i64,
    ) -> io::Result<Option<Plan>> {
        if now < pass.next_stock {
            return Ok(None);
        }
        let mut end = false;
        if pass.stock.is_empty() {
            let start = Instant::now();
            let page = db.clan_stock_page(c.id, pass.stock_after);
            pass.page_us = Some(elapsed_us(start));
            pass.stock = page?;
            end = pass.stock.len() < 16;
            pass.stock.reverse();
        }
        let mut inspected = 0;
        while let Some(lot) = pass.stock.pop() {
            pass.stock_after = lot.object;
            if !economy::transferable(w, lot.id) {
                continue;
            }
            if let Some(p) = self.match_item(w, c.id, &c.members, lot, None, now) {
                return Ok(Some(p));
            }
            inspected += 1;
            if inspected >= 2 {
                return Ok(None);
            }
        }
        if end {
            pass.stock_after = 0;
            pass.next_stock = now.saturating_add(30_000);
        }
        Ok(None)
    }

    fn review_spares(
        &self,
        w: &LoadedWorldData,
        c: &SimClan,
        pass: &mut Cursor,
        now: i64,
    ) -> Option<Plan> {
        if now < pass.next_spares || c.members.len() < 2 {
            return None;
        }
        // The pass resumes within a large inventory instead of repeatedly
        // offering the first unsuitable item. Never use a party-held bag.
        let mut attempts = 0;
        while pass.donor < c.members.len() && attempts < 4 {
            attempts += 1;
            let index = pass.donor;
            let after = std::mem::take(&mut pass.item_after);
            pass.donor += 1;
            let Some(&i) = self.by_id.get(&c.members[index]) else {
                continue;
            };
            let b = &self.bots[i];
            if b.phase != "cold" || b.party_id.is_some() || !self.free_for_gear(b, c.id) {
                continue;
            }
            let mut inspected = 0;
            for row in &b.profile.as_ref()?.kit.items {
                if row.id <= after || !b.clan_spare(w, row) {
                    continue;
                }
                inspected += 1;
                let lot = Lot {
                    object: row.id,
                    id: row.self_id,
                    enchant: row.enchant,
                    amount: 1,
                    reserved: 0,
                };
                if let Some(mut p) = self.match_item(w, c.id, &c.members, lot, Some(b), now) {
                    p.offer = Some(Offer {
                        giver: b.id,
                        asking: self.gear_ask(w, b, p, now),
                    });
                    pass.donor = index;
                    pass.item_after = row.id;
                    return Some(p);
                }
                if inspected >= 2 {
                    pass.donor = index;
                    pass.item_after = row.id;
                    return None;
                }
            }
            if inspected != 0 {
                break;
            }
        }
        if pass.donor >= c.members.len() {
            pass.donor = 0;
            pass.next_spares = now.saturating_add(60_000);
        }
        None
    }

    fn settle_gear(
        &mut self,
        db: &mut WorldStore,
        owner: Owner,
        p: Plan,
        now: i64,
    ) -> io::Result<()> {
        let b = &self.bots[p.wearer];
        let mut rows = vec![bot_life_row(b, now)];
        let mut bags = vec![b.bag.changes(b.id)];
        let expected = &b.loaded_profile().kit.items;
        let mut event = serde_json::json!({"operation":"gear_exchange","clanId":owner.clan,
            "selfId":p.lot.id,"at":now});
        let conflicts = l2_clan_core::clan_rules_ext::warehouse_equip_conflict_slots(p.slot);
        event["returned"] = Value::Array(
            expected
                .iter()
                .filter(|r| r.equipped && conflicts.contains(&r.slot))
                .map(|r| serde_json::json!({"selfId":r.self_id,"enchant":r.enchant}))
                .collect(),
        );
        let mut stats: Value =
            serde_json::from_str(&rows[0].stats_json).map_err(io::Error::other)?;
        stats["lastClanWarehouseTransfer"] = event.clone();
        rows[0].stats_json = stats.to_string();
        if let Some(o) = p.offer {
            let g = &self.bots[self.by_id[&o.giver]];
            rows.push(bot_life_row(g, now));
            bags.push(g.bag.changes(g.id));
        }
        // The transaction compares only equipped slots, never a stale
        // copy of every item and stack the owner is carrying.
        let order = writer::Order {
            owner,
            plan: p,
            event,
            expected: expected.iter().filter(|r| r.equipped).cloned().collect(),
        };
        if matches!(p.release, Release::Autonomous) && self.persist_tx.is_some() {
            self.queue_warehouse(rows, order)?;
            self.finance.warehouse.yield_exchange = true;
            self.finance.warehouse.gear_window = Some(self.next_persist_ms);
            return Ok(());
        }
        let result = order.transfer(db, &rows, &bags)?;
        order.publish(self, &result);
        self.accept_clan_batch(&rows, result.items);
        Ok(())
    }

    pub(in crate::game_server::bots::living_world) fn exchange_clan_gear(
        &mut self,
        w: &LoadedWorldData,
        db: &mut WorldStore,
        now: i64,
    ) {
        if self.receipt.is_some() || self.clans.is_empty() {
            return;
        }
        // Leave at least one free writer turn for personal upgrades,
        // shots and rolling snapshots even with a full warehouse.
        if self.persist_tx.is_some()
            && (std::mem::take(&mut self.finance.warehouse.yield_exchange)
                || now >= self.next_persist_ms
                    && self.finance.warehouse.gear_window == Some(self.next_persist_ms))
        {
            return;
        }
        let timer = Instant::now();
        for _ in 0..self.clans.len().min(8) {
            let board = &mut self.finance.warehouse;
            let i = board.cursor % self.clans.len();
            board.cursor = i + 1;
            let c = &self.clans[i];
            let id = c.id;
            if c.level < 1 || c.members.is_empty() || !self.by_id.contains_key(&c.leader_id) {
                continue;
            }
            let mut pass = board.passes.remove(&id).unwrap_or_default();
            if now < pass.next_stock && now < pass.next_spares {
                board.passes.insert(id, pass);
                continue;
            }
            self.work.clan_gear_reviews += 1;
            let review = Instant::now();
            let result = self.review_stock(w, db, c, &mut pass, now);
            let read = pass.page_us.take();
            if read.is_some() {
                self.work.clan_stock_pages += 1;
            }
            let peak = &mut self.work.peak_us;
            peak.clan_stock_read = peak.clan_stock_read.max(read.unwrap_or_default());
            peak.clan_stock_match = peak
                .clan_stock_match
                .max(elapsed_us(review).saturating_sub(read.unwrap_or_default()));
            let spares = Instant::now();
            let result = result.map(|p| p.or_else(|| self.review_spares(w, c, &mut pass, now)));
            self.work.peak_us.clan_spare_match =
                self.work.peak_us.clan_spare_match.max(elapsed_us(spares));
            let settle = Instant::now();
            let mut done = true;
            match result {
                Ok(None) => done = false,
                Ok(Some(plan)) => {
                    if let Err(err) = self.settle_gear(db, c.account(), plan, now) {
                        self.finance_failure(id, &err);
                    } else {
                        pass.next_stock = 0;
                    }
                }
                Err(err) => self.finance_failure(id, &err),
            }
            self.work.peak_us.clan_gear_submit =
                self.work.peak_us.clan_gear_submit.max(elapsed_us(settle));
            self.finance.warehouse.passes.insert(id, pass);
            if done || elapsed_us(timer) >= 800 {
                break;
            }
        }
        let peak = &mut self.work.peak_us;
        peak.clan_gear = peak.clan_gear.max(elapsed_us(timer));
    }
}

#[cfg(test)]
mod tests;
