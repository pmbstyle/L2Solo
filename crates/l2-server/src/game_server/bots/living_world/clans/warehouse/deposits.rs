//! A clan member can equip a player's deposit, but may never turn that
//! request into generic control of the player's warehouse or wallet.
use super::*;
use crate::game_server::{OutboundCmd, WorldState, bots::chatter};

#[derive(Debug, Clone, Copy)]
pub(super) struct Receipt {
    pub clan: i64,
    pub member: i64,
    pub item: u32,
    pub enchant: i16,
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn pending_deposit_due(&self, now: i64) -> bool {
        now >= self.finance.warehouse.next_deposit
    }
    pub(in crate::game_server::bots::living_world) fn record_deposit_error(
        &mut self,
        err: &io::Error,
        now: i64,
    ) {
        self.finance.warehouse.next_deposit = now.saturating_add(5000);
        self.finance_failure(0, err);
    }
    pub(in crate::game_server::bots::living_world) fn deposit_step(
        &mut self,
        world: &LoadedWorldData,
        db: &mut WorldStore,
        focus: Option<i64>,
        now: i64,
    ) -> io::Result<bool> {
        if self.receipt.is_some() {
            return Ok(false);
        }
        let Some(deposit) = db.pending_clan_gear(focus, now)? else {
            if focus.is_none() {
                self.finance.warehouse.next_deposit = now.saturating_add(5000)
            }
            return Ok(false);
        };
        let owner = deposit.owner;
        let clan = owner.clan;
        let stock = deposit.lot;
        let action = deposit.action;
        if owner.level < 1
            || stock.object <= 0
            || stock.amount != 1
            || !economy::transferable(world, stock.id)
        {
            db.defer_clan_gear(action, "stock_changed", false, now)?;
            return Ok(true);
        }
        if deposit.ordered || stock.reserved > 0 {
            db.defer_clan_gear(action, "stock_reserved", true, now)?;
            return Ok(true);
        }
        // Membership is indexed independently from the list of simulated
        // leaders, including human-led clans. Read it anew on every retry.
        let members = self.chatter.members(clan);
        let Some(mut plan) = self.match_item(world, clan, members, stock, None, now) else {
            let busy = members.iter().filter_map(|m| self.by_id.get(m)).any(|&i| {
                let b = &self.bots[i];
                b.clan_id == clan
                    && adventurer(b)
                    && !self.free_for_gear(b, clan)
                    && (!b.clan_kit_ready() || b.clan_fit(world, stock.id, stock.enchant).is_some())
            });
            db.defer_clan_gear(
                action,
                if busy { "member_busy" } else { "no_upgrade" },
                busy,
                now,
            )?;
            return Ok(true);
        };
        plan.release = Release::Deposit(action);
        if let Err(e) = self.settle_gear(db, owner, plan, now) {
            db.defer_clan_gear(action, "inventory_changed", true, now)?;
            self.finance_failure(clan, &e);
        }
        Ok(true)
    }

    pub(super) fn receipt(&mut self, clan: i64, plan: Plan) {
        let board = &mut self.finance.warehouse;
        if board.receipts.len() < 8 {
            board.receipts.push(Receipt {
                clan,
                member: self.bots[plan.wearer].id,
                item: plan.lot.id,
                enchant: plan.lot.enchant,
            });
        }
    }
}

pub(in crate::game_server) fn track_trades(state: &mut WorldState) {
    let now = crate::game_server::bots::companions::gifts::now(state);
    let WorldState { sessions, sim, .. } = state;
    sim.living.protect_trades(sessions.values().flat_map(|s| {
        s.active_trade
            .as_ref()
            .map(|t| t.partner_char_id)
            .into_iter()
            .chain(s.outgoing_trade_request.as_ref().map(|t| t.target_char_id))
            .chain(s.bot_dialogue.reserved(now))
    }));
}

pub(in crate::game_server) fn announce(
    w: &LoadedWorldData,
    state: &mut WorldState,
    out: &mut Vec<OutboundCmd>,
) {
    let queue = &mut state.sim.living.finance.warehouse.receipts;
    if queue.is_empty() {
        return;
    }
    let mut pending = std::mem::take(queue);
    for r in pending.drain(..) {
        if !state.sim.config.bot_population.clan_chat_enabled
            || !state
                .char_to_conn
                .values()
                .any(|&cid| chatter::listener(state, cid, r.clan))
        {
            continue;
        }
        let Some(wire) = w.item_wire.get(&r.item) else {
            continue;
        };
        let item = if r.enchant > 0 {
            format!("+{} {}", r.enchant, wire.name)
        } else {
            wire.name.clone()
        };
        let seed = chatter::clock(state) as u64 ^ r.member as u64 ^ r.item as u64;
        let line = chatter::party_line(
            state,
            r.member,
            "clan.warehouse",
            &[("item".into(), item)],
            &[],
            seed,
        );
        if let Some(line) = line {
            chatter::send(state, r.clan, r.member, &[line], out);
        }
    }
    state.sim.living.finance.warehouse.receipts = pending;
}

pub(in crate::game_server) fn deposited(
    world: &LoadedWorldData,
    store: &Mutex<WorldStore>,
    state: &mut WorldState,
    clan: i64,
    out: &mut Vec<OutboundCmd>,
) {
    if !state.sim.config.bot_population.enabled {
        return;
    }
    track_trades(state);
    let now = state.epoch_now_ms();
    let l = &mut state.sim.living;
    l.finance.warehouse.next_deposit = 0;
    l.wake_clan_supplies();
    l.wake_order(clan);
    // Don't delay a completed C4 deposit behind the checkpoint thread.
    // The durable receipt owns the retry after a lock conflict or restart.
    if let Ok(mut db) = store.try_lock()
        && l.inventory_ready()
    {
        let started = Instant::now();
        for _ in 0..8 {
            match l.deposit_step(world, &mut db, Some(clan), now) {
                Ok(true) => l.reload_committed_kits(world, &mut db),
                Ok(false) => break,
                Err(e) => {
                    l.finance_failure(clan, &e);
                    break;
                }
            }
            if elapsed_us(started) > 2_000 {
                break;
            }
        }
        l.refill_from_clan(world, &mut db, now);
    }
    announce(world, state, out);
}
