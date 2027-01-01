//! An XP payment, not a party membership or a swing, closes a shared hunt.
//! Workers aggregate receipts; only the world owner modifies relationships.
use super::living_world::LivingWorld;
use crate::game_server::{WorldState, arena};
use l2_hot_world_core::FLAG_ALIVE;
use std::collections::HashMap;

const N: usize = 9;
const COMBAT_GAP: i64 = 15_000;
const PAIRS: usize = N * (N - 1) / 2;

#[derive(Clone, Debug, Copy, Default, PartialEq, Eq)]
pub(in crate::game_server) struct Paid {
    ids: [i64; N],
    n: usize,
}
impl Paid {
    pub(in crate::game_server) fn award(&mut self, id: i64, xp: i64, sp: i64) {
        if id > 0 && (xp > 0 || sp > 0) && self.n < N && !self.members().contains(&id) {
            self.ids[self.n] = id;
            self.n += 1;
        }
    }
    fn members(&self) -> &[i64] {
        &self.ids[..self.n]
    }
    pub(super) fn batch(self, receipts: &mut Vec<Receipt>, at: i64, active: i64) {
        if self.n < 2 {
            return;
        }
        let ms = active.clamp(0, HOUR.into()) as u32;
        if let Some(prev) = receipts
            .last_mut()
            .filter(|row| row.paid == self && at >= row.at)
        {
            prev.ms = prev.ms.saturating_add(ms).min(HOUR);
            prev.at = at;
            return;
        }
        receipts.push(Receipt { paid: self, at, ms });
    }
    pub(in crate::game_server) fn settle(self, state: &mut WorldState, npc: u32) {
        let combat = state.sim.living.bot_visibility.hunts.rows.remove(&npc);
        if self.n < 2 || !ordinary(state, npc) {
            return;
        }
        let now = state.epoch_now_ms();
        let mut eligible = Self::default();
        let mut bots = Self::default();
        for &id in self.members() {
            let key = id as u32;
            if arena::is_arena_opponent(state, key)
                || arena::is_duel_active_for_player(state, key)
                || !state
                    .hot_world
                    .get_entity(key)
                    .is_some_and(|e| e.flags & FLAG_ALIVE != 0 && e.hp > 0.)
            {
                continue;
            }
            if state.char_to_conn.contains_key(&id) {
                eligible.award(id, 1, 0);
            } else if active(state, id) {
                eligible.award(id, 1, 0);
                bots.award(id, 1, 0);
            }
        }
        let player_clan = |id| {
            state
                .char_to_conn
                .get(&id)
                .and_then(|conn| state.sessions.get(conn))
                .and_then(|s| s.actor.as_ref())
                .map_or(0, |a| a.clan_id)
        };
        eligible.credit(
            &mut state.sim.living,
            bots.members(),
            now,
            player_clan,
            |a, b| combat.as_ref().map_or(0, |r| r.duration(a, b)),
        );
    }

    fn credit(
        &self,
        l: &mut LivingWorld,
        sources: &[i64],
        at: i64,
        player_clan: impl Fn(i64) -> i64,
        mut elapsed: impl FnMut(i64, i64) -> u32,
    ) {
        if self.n < 2 || sources.is_empty() {
            return;
        }
        l.work.shared_hunts += 1;
        for &id in sources {
            let Some(&slot) = l.by_id.get(&id) else {
                continue;
            };
            let mut changed = false;
            for &peer in self.members() {
                if peer == id {
                    continue;
                }
                let player = !sources.contains(&peer);
                let ms = elapsed(id, peer);
                if l.bots[slot].record_hunt(peer, player, at, ms) {
                    let clan = if player { player_clan(peer) } else { 0 };
                    l.hunt_report(id, peer, clan, at);
                    l.work.hunt_memories += 1;
                    changed = true;
                }
            }
            if changed {
                l.link_snapshot(id)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Receipt {
    paid: Paid,
    at: i64,
    ms: u32,
}
impl Receipt {
    pub(super) fn settle(self, l: &mut LivingWorld) {
        self.paid
            .credit(l, self.paid.members(), self.at, |_| 0, |_, _| self.ms);
    }
}

pub(super) const HOUR: u32 = 3_600_000;
pub(super) const HUNT_GAP: i64 = 45 * 60_000;

// Unordered pairs share combat samples. Directed trust and rate limits are
// evaluated separately at payment. This is bounded by the nine party slots.
struct Combat {
    group: Paid,
    at: i64,
    ms: [u32; PAIRS],
}

impl Default for Combat {
    fn default() -> Self {
        Self {
            group: Paid::default(),
            at: 0,
            ms: [0; PAIRS],
        }
    }
}

fn pair(i: usize, j: usize) -> usize {
    let (lo, hi) = (i.min(j), i.max(j));
    debug_assert!(lo < hi && hi < N);
    hi * (hi - 1) / 2 + lo
}
impl Combat {
    fn duration(&self, a: i64, b: i64) -> u32 {
        let index = |x| self.group.members().iter().position(|&e| e == x);
        match (index(a), index(b)) {
            (Some(i), Some(j)) if i != j => self.ms[pair(i, j)],
            _ => 0,
        }
    }
    fn hit(&mut self, group: Paid, now: i64) {
        let gap = now.saturating_sub(self.at);
        let elapsed = if (0..=COMBAT_GAP).contains(&gap) {
            gap as u32
        } else {
            0
        };
        if self.group == group {
            for t in &mut self.ms[..group.n * (group.n - 1) / 2] {
                *t = t.saturating_add(elapsed).min(HOUR);
            }
        } else {
            let mut next = [0; PAIRS];
            let mut old = [None; N];
            for (i, &id) in group.members().iter().enumerate() {
                old[i] = self.group.members().iter().position(|&e| e == id);
                for j in 0..i {
                    if let (Some(a), Some(b)) = (old[i], old[j]) {
                        next[pair(i, j)] = self.ms[pair(a, b)].saturating_add(elapsed).min(HOUR);
                    }
                }
            }
            self.ms = next;
            self.group = group;
        }
        self.at = self.at.max(now);
    }
}
#[derive(Default)]
pub(super) struct Activity {
    rows: HashMap<u32, Combat>,
    prune_at: i64,
}
impl Activity {
    pub(super) fn forget(&mut self, id: i64) {
        for r in self.rows.values_mut() {
            if let Some(i) = r.group.members().iter().position(|&x| x == id) {
                r.group.ids[i] = 0;
            }
        }
    }
    fn sample(&mut self, npc: u32, group: Paid, now: i64, fresh: bool) {
        if now >= self.prune_at {
            self.rows.retain(|_, r| now.saturating_sub(r.at) <= 600_000);
            self.prune_at = now.saturating_add(30_000);
        }
        if fresh || group.n < 2 {
            self.rows.remove(&npc);
        }
        if group.n >= 2 {
            self.rows.entry(npc).or_default().hit(group, now)
        }
    }
}

fn active(state: &WorldState, id: i64) -> bool {
    let l = &state.sim.living;
    l.by_id
        .get(&id)
        .is_some_and(|&i| !l.bots[i].dead && l.bots[i].hp > 0.)
        && l.bot_visibility.is_tracked(id)
        && !state.char_to_conn.contains_key(&id)
}

pub(super) fn ordinary(state: &WorldState, npc: u32) -> bool {
    state
        .npc_world
        .npcs
        .get(&npc)
        .is_some_and(|n| n.template.kind == "Monster" && !n.template.raid_boss)
        && !state.npc_world.minion_leader_by_npc.contains_key(&npc)
}

/// Called only on positive damage. A summon is represented by its owner.
pub(in crate::game_server) fn hit(state: &mut WorldState, npc: u32, owner: u32, fresh: bool) {
    let id = i64::from(owner);
    let l = &state.sim.living;
    if l.bots.is_empty() || !ordinary(state, npc) {
        return;
    }
    let group = state
        .sim
        .parties
        .group_for_char(id)
        .map(|(_, g)| g.roster.members())
        .or_else(|| l.hunting_party(id));
    let mut near = Paid::default();
    if let Some(group) = group
        && let Some(pos) = state.hot_world.get_entity(npc)
    {
        for &m in group {
            if !active(state, m) {
                continue;
            }
            if let Some(p) = state.hot_world.get_entity(m as u32)
                && p.flags & FLAG_ALIVE != 0
                && p.hp > 0.
                && (p.x - pos.x).powi(2) + (p.y - pos.y).powi(2) <= 2500. * 2500.
            {
                near.award(m, 1, 0);
            }
        }
    }
    let now = state.epoch_now_ms();
    state
        .sim
        .living
        .bot_visibility
        .hunts
        .sample(npc, near, now, fresh);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn paid(ids: &[i64]) -> Paid {
        let mut group = Paid::default();
        for &id in ids {
            group.award(id, 0, 1)
        }
        group
    }
    #[test]
    fn combat_only_counts_continuous_pairs_and_discards_lost_registrations() {
        let mut a = Activity::default();
        for (at, ids) in [
            (1000, [1, 2, 3]),
            (2000, [3, 1, 2]),
            (4000, [1, 2, 4]),
            (20_000, [4, 2, 1]),
            (21_000, [4, 2, 1]),
        ] {
            a.sample(41, paid(&ids), at, false);
        }
        let c = &a.rows[&41];
        assert_eq!(c.duration(1, 2), 4000);
        assert_eq!(c.duration(4, 1), 1000);
        assert_eq!(c.duration(3, 1), 0);
        a.forget(2);
        a.sample(41, paid(&[4, 1, 2]), 22_000, false);
        let c = &a.rows[&41];
        assert_eq!(c.duration(4, 1), 2000);
        assert_eq!(c.duration(1, 2), 0);
        a.sample(41, paid(&[1]), 23_000, false);
        assert!(a.rows.is_empty());
        a.sample(41, paid(&[1, 2]), 24_000, false);
        a.sample(41, paid(&[2, 1]), 25_000, true);
        assert_eq!(a.rows[&41].duration(1, 2), 0);
    }
    #[test]
    fn no_xp_no_credit_and_a_cold_slice_emits_once_per_unchanged_roster() {
        let mut p = paid(&[1, 1, 0]);
        p.award(2, 0, 0);
        let mut rows = vec![];
        p.batch(&mut rows, 200, 80);
        assert!(rows.is_empty());
        p.award(2, 5, 0);
        p.batch(&mut rows, 400, 50);
        p.batch(&mut rows, 600, 60);
        paid(&[1, 3]).batch(&mut rows, 700, 50);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].at, rows[0].ms), (600, 110));
        assert_eq!(rows[0].paid.members(), [1, 2]);
    }

    #[test]
    fn nine_people_use_exactly_thirty_six_combat_clocks() {
        let group = paid(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        let mut c = Combat::default();
        c.hit(group, 1000);
        c.hit(group, 16000);
        c.hit(paid(&[9, 8, 7, 6, 5, 4, 3, 2, 1]), 17000);
        assert_eq!(c.ms, [16000; 36]);
        assert_eq!(c.duration(9, 1), 16000);
        assert_eq!(c.duration(9, 10), 0);
    }
}
