//! Asynchronous paid casting in the world tick. Orders own no DB lock or
//! actor reference. Every spell is independently validated at both edges.
use super::chat::{self, Pair};
use super::*;
use crate::game_server::{
    bots::{bot_visibility::broadcast_bot_packet_in_state, hot_bot_combat::set_actor_vitals},
    *,
};
use crate::persistence::bot_support::SupportPayment;
use l2_c4_protocol::game_responses::{
    encode_magic_skill_canceld, encode_magic_skill_launched, encode_skill_started,
};

pub(super) struct Order {
    quote: Quote,
    conn: Option<u64>,
    stack: Option<i64>,
    index: usize,
    completed: usize,
    spent: i64,
    release: Option<u64>,
}
impl Service {
    pub(in crate::game_server) fn release(&mut self, seller: i64) {
        if let Some(customer) = self.bookings.remove(&seller)
            && self.bookings.get(&customer) == Some(&seller)
        {
            self.bookings.remove(&customer);
        }
    }
    pub(in crate::game_server) fn cancel_for(&mut self, player: i64) {
        self.orders
            .retain(|j| j.quote.player != player && j.quote.seller != player);
        self.release(player);
        self.bookings.retain(|_, c| *c != player);
    }
    #[inline]
    pub(in crate::game_server) fn booked(&self, seller: i64) -> bool {
        !self.bookings.is_empty() && self.bookings.contains_key(&seller)
    }
    /// Only AI-to-AI bookings are reciprocal. A player's trade or paid
    /// casting slot cannot be preempted by a third-party invitation.
    pub(in crate::game_server) fn background_pair(&self, id: i64) -> bool {
        self.bookings
            .get(&id)
            .is_some_and(|p| self.bookings.get(p) == Some(&id))
    }
    pub(in crate::game_server) fn confirm(&mut self, quote: Quote, conn: u64, stack: Option<i64>) {
        self.enqueue(quote, Some(conn), stack)
    }
    pub(super) fn enqueue(&mut self, quote: Quote, conn: Option<u64>, stack: Option<i64>) {
        self.orders.push_back(Order {
            quote,
            conn,
            stack,
            index: 0,
            completed: 0,
            spent: 0,
            release: None,
        });
    }
}

enum Step {
    Pending,
    Skip,
    Stop,
    Applied,
}

impl Order {
    fn fee(&self) -> i64 {
        let n = self.quote.spells.len() as i64;
        self.quote.price / n + i64::from((self.index as i64) < self.quote.price % n)
    }

    fn advance(
        &mut self,
        world: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        now: u64,
        wall: u64,
        out: &mut Vec<OutboundCmd>,
    ) -> Step {
        let q = &self.quote;
        let seller = q.seller;
        if state.sim.living.services.bookings.get(&seller) != Some(&q.player) {
            return Step::Stop;
        }
        let pair = if let Some(conn) = self.conn {
            if !trade::buff_customer_ready(state, conn, q.player) {
                return Step::Stop;
            }
            chat::pair(state, conn, q.player, seller).ok()
        } else {
            nearby::pair(state, q.player, seller)
        };
        let Some(pair) = pair else {
            return Step::Stop;
        };
        let b = &state.sim.living.bots[pair.slot];
        let (id, rank) = q.spells[self.index];
        let Some(spell) = b.profile.as_ref().and_then(|p| {
            p.tactics
                .buffs
                .iter()
                .find(|s| s.template.id == id && s.template.level == rank)
        }) else {
            return Step::Stop;
        };
        if pair.distance > spell.range.min(900.) || (pair.from.mp as f64) < spell.cost {
            return Step::Stop;
        }
        if self.release.is_some_and(|at| wall < at) {
            return Step::Pending;
        }
        let buyer = match self.conn {
            Some(conn) => chat::recipient(&state.sessions[&conn], wall),
            None => nearby::recipient(&state.sim.living, q.player, now),
        };
        if !b.buffs.available(id, now) || !buyer.is_some_and(|r| r.missing(spell)) {
            return Step::Skip;
        }
        let impair = b.buffs.control(now);
        let point = |a: &l2_hot_world_core::EntitySnapshot| {
            (a.x.round() as i32, a.y.round() as i32, a.z.round() as i32)
        };
        let (x, y, z) = point(&pair.from);
        if !l2_hot_combat_core::can_cast(&impair, spell.magic)
            || !state.geodata.has_line_of_sight((x, y, z), point(&pair.to))
        {
            return Step::Stop;
        }
        if self.release.is_none() {
            let delay = spell.ms.clamp(250, i32::MAX as u64);
            self.release = Some(wall.saturating_add(delay));
            let pkt = encode_skill_started(
                seller as i32,
                q.player as i32,
                id as i32,
                rank,
                delay as i32,
                spell.reuse.min(i32::MAX as u64) as i32,
                x,
                y,
                z,
            );
            broadcast_bot_packet_in_state(state, seller, &pkt, out);
            return Step::Pending;
        }
        // Retry a contended persistence lane without blocking the world thread.
        // No spell, payment, or cooldown has changed while we wait.
        if wall.saturating_sub(self.release.expect("service release time is set")) > 5000 {
            return Step::Stop;
        }
        let spell = spell.clone();
        self.land(world, store, state, pair, &spell, now, wall, out)
    }

    #[allow(clippy::too_many_arguments)]
    fn land(
        &mut self,
        world: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        pair: Pair,
        spell: &Buff,
        now: u64,
        wall: u64,
        out: &mut Vec<OutboundCmd>,
    ) -> Step {
        let q = &self.quote;
        let fee = self.fee();
        let b = &state.sim.living.bots[pair.slot];
        if b.adena
            .checked_add(fee)
            .is_none_or(|v| v > i64::from(i32::MAX))
        {
            return Step::Stop;
        }
        let next_mp = (pair.from.mp as f64 - spell.cost.max(0.)).max(0.) as f32;
        let items = if let Some(conn) = self.conn {
            let Ok(mut db) = store.try_lock() else {
                return Step::Pending;
            };
            if !state.sim.living.inventory_ready() {
                return Step::Pending;
            }
            let mut pending = state.sessions[&conn].effects.clone();
            let mut sequence = state.npc_world.next_effect_seq;
            let mut eff = (*spell.template).clone();
            eff.expires_at_ms = Some(wall.saturating_add(spell.duration));
            eff.source_id = q.seller as u32;
            if effects::apply_to_store(&mut pending, &mut sequence, eff, wall).is_none() {
                return Step::Skip;
            }
            let payment = SupportPayment {
                customer: q.player,
                seller: q.seller,
                adena_stack: self.stack,
                price: fee,
                next_mp: next_mp as f64,
                effects: &effects::serialize_effects_json(&pending, wall),
            };
            let Ok(items) = db.settle_support(payment) else {
                return Step::Stop;
            };
            // Publish precisely the store committed above. Re-running the
            // resolver after payment could displace a different effect.
            let session = state.sessions.get_mut(&conn).expect("active connection has a session");
            session.next_effect_expiry_ms = effects::next_expiry_ms(&pending);
            session.effects = pending;
            state.npc_world.next_effect_seq = sequence;
            items
        } else {
            if !nearby::receive(
                world,
                &mut state.sim.living,
                q,
                spell,
                fee,
                now,
                self.completed == 0,
            ) {
                return Step::Stop;
            }
            Vec::new()
        };
        let b = &mut state.sim.living.bots[pair.slot];
        b.adena += fee;
        b.buffs.reserve(spell.template.id, now, spell.reuse);
        if self.completed == 0 {
            b.remember(
                q.player,
                Interaction::BuffService,
                self.conn.is_some(),
                now as i64,
            );
            state.sim.living.work.buff_customers += u64::from(self.conn.is_some());
            state.sim.living.work.hot_buff_sales += 1;
        }
        let launched = encode_magic_skill_launched(
            q.seller as i32,
            spell.template.id as i32,
            spell.template.level,
            &[q.player as i32],
        );
        broadcast_bot_packet_in_state(state, q.seller, &launched, out);
        set_actor_vitals(
            world,
            store,
            state,
            q.seller,
            pair.from.hp as f64,
            next_mp as f64,
            out,
        );
        if let Some(conn) = self.conn {
            if fee > 0 {
                let list = build_items_list_sorted_packet(false, &items);
                queue_send(&mut state.sessions, conn, &list, out);
            }
            effects::refresh_player_after_effect_change(world, store, state, conn, wall, true, out);
        }
        self.spent += fee;
        self.completed += 1;
        state.sim.living.work.buff_service_casts += 1;
        state.sim.living.work.buff_revenue += fee as u64;
        Step::Applied
    }
}

/// Called under the world lock after party admission. The only point at
/// which money changes hands is a completed spell in Order::advance.
/// Remove the pending tail without altering past payments, effects or MP.
pub(in crate::game_server::bots) fn interrupt_background(
    state: &mut WorldState,
    id: i64,
    out: &mut Vec<OutboundCmd>,
) {
    let l = &mut state.sim.living;
    if !l.services.background_pair(id) {
        return;
    }
    let mut casting = None;
    let before = l.services.orders.len();
    l.services.orders.retain(|j| {
        if j.conn.is_some() || (j.quote.player != id && j.quote.seller != id) {
            return true;
        }
        if j.release.is_some() {
            casting = Some(j.quote.seller);
        }
        false
    });
    l.work.buff_service_interruptions += (before - l.services.orders.len()) as u64;
    l.services.release(id);
    if let Some(caster) = casting {
        let cancel = encode_magic_skill_canceld(caster as i32);
        broadcast_bot_packet_in_state(state, caster, &cancel, out);
    }
}

pub(in crate::game_server::bots) fn tick(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now: u64,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let pending = state.sim.living.services.orders.len();
    for _ in 0..pending {
        let mut job = state
            .sim
            .living
            .services
            .orders
            .pop_front()
            .expect("queue length was checked");
        let step = job.advance(world, store, state, now, wall, out);
        if matches!(step, Step::Skip | Step::Stop) && job.release.is_some() {
            let cancel = encode_magic_skill_canceld(job.quote.seller as i32);
            broadcast_bot_packet_in_state(state, job.quote.seller, &cancel, out);
        }
        if matches!(step, Step::Applied | Step::Skip) {
            job.index += 1;
            job.release = None;
        }
        if !matches!(step, Step::Stop) && job.index < job.quote.spells.len() {
            state.sim.living.services.orders.push_back(job);
            continue;
        }
        let q = &job.quote;
        state.sim.living.services.release(q.seller);
        if job.completed < q.spells.len() {
            state.sim.living.work.buff_service_interruptions += 1;
        }
        if let Some(conn) = job.conn
            && state.char_to_conn.get(&q.player) == Some(&conn)
        {
            let text = format!(
                "Applied {} of {} buffs. Paid {} Adena.",
                job.completed,
                q.spells.len(),
                job.spent
            );
            chat::reply(state, conn, q.seller, &text, out);
        }
    }
}
