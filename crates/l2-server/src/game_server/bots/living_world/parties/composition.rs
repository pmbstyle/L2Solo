//! BackgroundPartyComposition.buildAround. Keep the world's field, clan and
//! level gates. Within them compare support, reciprocal memory, runs together,
//! level gap, personality and ID, in that order.
//!
//! A fresh hunter has no pair-specific preference. Each level/role queue
//! provides its best such candidate. Only the union of the current members'
//! known edges needs a second look. No all-pairs matrix or database queries.
use super::*;
use l2_bot_party_core::party_rules::SUPPORT_ROLES;
use std::cmp::Reverse;
const OTHER: usize = SUPPORT_ROLES.len();
const RANGE: i32 = DEFAULT_LEVEL_RANGE as i32;

fn role(b: &BotState) -> usize {
    SUPPORT_ROLES
        .iter()
        .position(|r| *r == b.role)
        .unwrap_or(OTHER)
}
fn tendency(b: &BotState, runs: u32, supports: usize) -> i32 {
    b.persona.map_or(0, |p| p.preference(runs, supports as u32))
}

#[derive(Default, Clone, Copy)]
struct Prior {
    score: f64,
    runs: u32,
}
#[derive(Default)]
struct Queue {
    base: Vec<usize>,
    // Lazily sort only the support counts that actually occur. Most queues
    // contain just one or two names, for which a scan is cheaper.
    ranks: Option<Box<[Vec<usize>; OTHER + 1]>>,
}
impl Queue {
    fn best(
        &mut self,
        bots: &[BotState],
        eligible: &[bool],
        known: &[Option<Prior>],
        supports: usize,
    ) -> Option<usize> {
        let key = |&i: &usize| (Reverse(tendency(&bots[i], 0, supports)), bots[i].id);
        if self.base.len() <= 8 {
            return self
                .base
                .iter()
                .copied()
                .filter(|&j| eligible[j] && known[j].is_none())
                .min_by_key(key);
        }
        let queue = &mut self.ranks.get_or_insert_with(Default::default)[supports];
        if queue.is_empty() {
            self.base.retain(|&j| eligible[j]);
            queue.extend_from_slice(&self.base);
            queue.sort_unstable_by_key(|i| Reverse(key(i)));
        }
        while queue.last().is_some_and(|&j| !eligible[j]) {
            queue.pop();
        }
        queue
            .iter()
            .rev()
            .copied()
            .find(|&j| eligible[j] && known[j].is_none())
    }
}

struct Bonds {
    // For each seated peer, list only candidate-specific changes over neutral.
    changes: Vec<Vec<(usize, Prior)>>,
    selected: Vec<Option<Prior>>,
    touched: Vec<usize>,
}
impl Bonds {
    fn new(bots: &[BotState], by_id: &HashMap<i64, usize>, eligible: &[bool], now: i64) -> Self {
        let mut changes = vec![vec![]; bots.len()];
        for (i, b) in bots.iter().enumerate().filter(|(i, _)| eligible[*i]) {
            let peer = |id: &i64| {
                by_id.get(id).copied().filter(|&j| {
                    j != i && eligible[j] && b.level.abs_diff(bots[j].level) <= 2 * RANGE as u32
                })
            };
            if let Some(journal) = &b.relations {
                for (id, w) in journal.party_edges(now) {
                    if let Some(j) = peer(&id) {
                        // The pair mean is symmetric. When comparing candidates,
                        // dividing by the common group size cannot change rank.
                        let d = Prior {
                            score: w * 0.5,
                            runs: 0,
                        };
                        changes[i].push((j, d));
                        changes[j].push((i, d));
                    }
                }
            }
            for (id, runs) in b.history.peers() {
                if let Some(j) = peer(&id) {
                    // Familiarity is directed: the candidate remembers the peer.
                    changes[j].push((i, Prior { score: 0., runs }));
                }
            }
        }
        Self {
            changes,
            selected: vec![None; bots.len()],
            touched: vec![],
        }
    }
    fn reset(&mut self) {
        for j in self.touched.drain(..) {
            self.selected[j] = None
        }
    }
    fn join(&mut self, idx: usize, eligible: &[bool]) {
        for &(j, delta) in &self.changes[idx] {
            if !eligible[j] {
                continue;
            }
            if self.selected[j].is_none() {
                self.touched.push(j);
            }
            let v = self.selected[j].get_or_insert_with(Default::default);
            v.score += delta.score;
            v.runs = v.runs.saturating_add(delta.runs);
        }
    }
}

#[cfg(test)]
pub(super) fn hunting_rosters(l: &LivingWorld, size: u8) -> Vec<Vec<i64>> {
    recruit(l, size, |_, _| true)
}

pub(super) fn available(l: &LivingWorld, bot: &BotState) -> bool {
    !(bot.dead
        || bot.activity != "hunting"
        || bot.party_id.is_some()
        || bot.has_escrow()
        || bot.material_request()
        || l.material_index.searching(bot.id)
        || bot.prefers_solo(l.last_tick_ms)
        || bot.on_ambition()
        || bot.observing_raid.is_some()
        || bot.errand.is_some()
        || l.services.booked(bot.id)
        || super::super::grounds::earning::commanded(bot)
        || bot.order_wait_until_ms > l.last_tick_ms
        || bot.phase != "cold"
        || is_seated_bot(bot)
        || bot.merchant_title.is_some()
        || bot.kill_progress > 0.
        || bot.hunt.as_ref().is_some_and(|m| m.engaged()))
}

pub(super) fn recruit(
    l: &LivingWorld,
    size: u8,
    mut joins: impl FnMut(usize, &BotState) -> bool,
) -> Vec<Vec<i64>> {
    let bots = &l.bots;
    let limit = usize::from(size).min(BACKGROUND_PARTY_LIMIT);
    if limit < 2 {
        return vec![];
    }
    type Queues = [Queue; OTHER + 1];
    let key = |i: usize| {
        let b = &bots[i];
        l.hunt_index
            .saved(&l.spots, &b.spot_id)
            .filter(|s| s.habitat.field > 0)
            .map(|s| (s.habitat.field, ""))
            .unwrap_or((0, b.spot_id.as_str()))
    };
    let mut pools: HashMap<((usize, &str), i64, i32), Queues> = HashMap::new();
    let mut eligible = vec![false; bots.len()];
    for (i, bot) in bots.iter().enumerate() {
        if !available(l, bot) || bot.direct_hunt() || !joins(i, bot) {
            continue;
        }
        eligible[i] = true;
        let r = role(bot);
        let spot = key(i);
        pools.entry((spot, 0, bot.level)).or_default()[r]
            .base
            .push(i);
        if bot.clan_id != 0 {
            pools.entry((spot, bot.clan_id, bot.level)).or_default()[r]
                .base
                .push(i);
        }
    }
    if pools.is_empty() {
        return vec![];
    }
    let mut bonds = Bonds::new(bots, &l.by_id, &eligible, l.last_tick_ms);
    let mut parties = vec![];
    for (i, leader) in bots.iter().enumerate() {
        if !eligible[i] {
            continue;
        }
        eligible[i] = false;
        let mut covered = [false; OTHER + 1];
        covered[role(leader)] = true;
        let mut members = [leader.id; BACKGROUND_PARTY_LIMIT];
        let mut count = 1;
        let field = key(i);
        bonds.reset();
        bonds.join(i, &eligible);
        while count < limit {
            let supports = covered[..OTHER].iter().filter(|&&yes| yes).count();
            let mut best = None;
            let mut consider = |j: usize, prior: Prior| {
                let b = &bots[j];
                let r = role(b);
                let priority = if covered[r] { OTHER } else { r };
                let score = (
                    priority,
                    -prior.score,
                    Reverse(prior.runs),
                    leader.level.abs_diff(b.level),
                    Reverse(tendency(b, prior.runs, supports)),
                    b.id,
                    j,
                );
                if best.is_none_or(|old| score < old) {
                    best = Some(score);
                }
            };
            for offset in -RANGE..=RANGE {
                let Some(level) = leader.level.checked_add(offset) else {
                    continue;
                };
                let Some(queues) = pools.get_mut(&(field, leader.clan_id, level)) else {
                    continue;
                };
                for q in queues {
                    if let Some(j) = q.best(bots, &eligible, &bonds.selected, supports) {
                        consider(j, Prior::default());
                    }
                }
            }
            for &j in &bonds.touched {
                let b = &bots[j];
                if eligible[j]
                    && (leader.clan_id == 0 || b.clan_id == leader.clan_id)
                    && b.level.abs_diff(leader.level) <= RANGE as u32
                    && key(j) == field
                {
                    consider(j, bonds.selected[j].expect("selected member has a bond"))
                }
            }
            let Some((_, _, _, _, _, id, j)) = best else {
                break;
            };
            eligible[j] = false;
            covered[role(&bots[j])] = true;
            members[count] = id;
            count += 1;
            bonds.join(j, &eligible);
        }
        if count > 1 {
            parties.push(members[..count].to_vec())
        }
    }
    parties
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::bots::living_world::tests::cold_progress_bot;
    use crate::persistence::bot_personas::Persona;
    use l2_bot_travel_core::persona_pk::{Inclinations, Traits};

    fn sample(n: i64) -> LivingWorld {
        let mut l = LivingWorld::default();
        l.last_tick_ms = 1000;
        for id in 1..=n {
            let mut b = cold_progress_bot(35, 35., 45., 30.);
            b.id = id;
            l.add_bot(b);
        }
        l
    }
    fn person(score: f64) -> Persona {
        Persona {
            archetype: "custom",
            drive: "social",
            traits: Traits::from_array([score; 7]),
            inclinations: Inclinations::from_array([0.; 3]),
        }
    }
    #[test]
    fn support_then_mutual_memory_then_runs_then_gap_then_persona() {
        let mut l = sample(27);
        l.bots[11].role = "healer".into();
        l.bots[0].remember(12, Interaction::Killed, false, 1000);
        l.bots[0].remember(23, Interaction::Healed, false, 1000);
        l.bots[19].remember(12, Interaction::Resurrected, false, 1000);
        l.bots[20].history.record(21, &[1, 12], 900);
        l.bots[20].level = 39;
        l.bots[0].remember(2, Interaction::Attacked, false, 1000);
        l.bots[1].persona = Some(person(1.));
        l.bots[2].persona = Some(person(0.8));
        l.bots[5].persona = Some(person(1.));
        l.bots[5].level = 34;
        l.bots[26].persona = Some(person(0.94));
        let groups = hunting_rosters(&l, 9);
        assert_eq!(groups[0], [1, 12, 20, 23, 21, 27, 3, 4, 5]);
        assert_eq!(groups.len(), 3);
        assert_eq!(
            groups.concat().into_iter().collect::<HashSet<_>>().len(),
            27
        );
    }

    #[test]
    fn negative_memory_cannot_hide_neutral_candidates_later_in_the_queue() {
        let mut l = sample(18);
        for id in 2..=16 {
            l.bots[(id - 1) as usize].remember(1, Interaction::Attacked, false, 1000);
        }
        l.bots[0].remember(18, Interaction::Resurrected, false, 1000);
        l.bots[17].spot_id = "elsewhere".into();
        assert_eq!(hunting_rosters(&l, 2)[0], [1, 17]);
    }

    // Exhaustive JS comparator on one eligible field. Detect stale sums when
    // roles, peers and the winning queue change in a dense roster.
    #[test]
    fn sparse_queues_match_full_ranking() {
        for seed in 0..30u64 {
            let mut l = sample(64);
            let mut rand = seed;
            let mut roll = |n: u64| {
                rand = hash64(rand.wrapping_add(331));
                rand % n
            };
            for b in &mut l.bots {
                b.level += roll(3) as i32;
                b.role = ["tank", "healer", "buffer", "dps", "dps", "dps"][roll(6) as usize].into();
                b.persona = Some(person(roll(100) as f64 / 100.));
                for _ in 0..roll(8) {
                    let peer = 1 + roll(64) as i64;
                    match roll(3) {
                        0 => b.history.record(b.id, &[peer], 1000),
                        1 => {
                            b.remember(peer, Interaction::Healed, false, 1000);
                        }
                        _ => {
                            b.remember(peer, Interaction::Killed, false, 1000);
                        }
                    }
                }
            }
            let limit = 2 + roll(8) as usize;
            let mut free = vec![true; l.bots.len()];
            let mut expected = vec![];
            let bots = &l.bots;
            for (i, leader) in bots.iter().enumerate() {
                if !free[i] {
                    continue;
                }
                free[i] = false;
                let mut picked = vec![leader.id];
                let mut covered = [false; OTHER + 1];
                covered[role(leader)] = true;
                while picked.len() < limit {
                    let mut best = None;
                    for (j, c) in bots.iter().enumerate().filter(|(j, _)| free[*j]) {
                        let directed = |x: &BotState, y: i64| {
                            x.feelings_for(y, 1000).map_or(0., |p| {
                                (p.affinity + 2. * p.trust - 2. * p.hostility - p.fear)
                                    .clamp(-100., 100.)
                            })
                        };
                        let memory = picked
                            .iter()
                            .map(|peer| {
                                (directed(c, *peer) + directed(&bots[l.by_id[peer]], c.id)) * 0.5
                            })
                            .sum::<f64>();
                        let runs = c
                            .history
                            .peers()
                            .filter(|(id, _)| picked.contains(id))
                            .map(|(_, n)| n)
                            .sum::<u32>();
                        let r = role(c);
                        let support = covered[..OTHER].iter().filter(|&&v| v).count();
                        let rank = (
                            if covered[r] { OTHER } else { r },
                            -memory,
                            Reverse(runs),
                            leader.level.abs_diff(c.level),
                            Reverse(tendency(c, runs, support)),
                            c.id,
                            j,
                        );
                        if best.is_none_or(|old| rank < old) {
                            best = Some(rank)
                        }
                    }
                    let Some((_, _, _, _, _, id, j)) = best else {
                        break;
                    };
                    free[j] = false;
                    picked.push(id);
                    covered[role(&bots[j])] = true;
                }
                if picked.len() > 1 {
                    expected.push(picked);
                }
            }
            assert_eq!(hunting_rosters(&l, limit as u8), expected, "seed {seed}");
        }
    }
}
