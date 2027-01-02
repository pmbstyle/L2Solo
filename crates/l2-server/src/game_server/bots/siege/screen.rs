//! BotSiegeTargets.selectGuard. Count commitments once per army, then
//! adjust in place as new orders replace old ones. Do not walk up a
//! battlement to melee an archer on the other side of a parapet.
use super::{
    assembly::Member,
    fight::{distance, location},
    *,
};
use l2_hot_world_core::FLAG_ALIVE;

mod pull;
mod room;

const ASSIGNEES: usize = 2;
const SCAN: f64 = 950.;
type Rank = (bool, bool, usize, bool, u32, u32);
struct Guard {
    id: u32,
    at: Point,
    origin: Point,
    victim: i64,
    ours: bool,
}

#[derive(Default)]
pub(super) struct Screen {
    guards: Vec<Guard>,
    formation: pull::Formation,
    threats: Vec<usize>,
    claims: HashMap<u32, usize>,
    choices: Vec<(Rank, usize)>,
    room: room::Targets,
}

pub(super) fn reach(b: &BotState, now: u64) -> f64 {
    let Some(p) = b.profile.as_ref() else {
        return 0.;
    };
    let mut reach = if p.weapon.is_bow() {
        p.attack_range
    } else {
        0.
    };
    if let Some(a) = p.tactics.attack(b, b.hp, b.mp, p.stats.p_atk, false, |id| {
        b.buffs.available(id, now)
    }) {
        reach = reach.max(a.skill.range);
    }
    if b.role == "tank"
        && let Some(a) = p.tactics.aggression.as_deref()
        && b.mp >= a.skill.mp_cost + b.max_mp * 0.08
        && b.buffs.available(a.skill.skill_id, now)
    {
        reach = reach.max(a.skill.range);
    }
    reach
}

impl Screen {
    pub fn collect(&mut self, s: &WorldState, a: &assembly::Army) {
        self.guards.clear();
        self.room.reset();
        self.formation.reset();
        self.threats.clear();
        self.claims.clear();
        let l = &s.sim.living;
        for g in &s.npc_world.siege_runtime.guards {
            if g.dead || g.castle_id != a.castle {
                continue;
            }
            let Some(id) = g.object_id else { continue };
            let Some(npc) = s.npc_world.npcs.get(&id).filter(|n| !n.dead) else {
                continue;
            };
            let Some(p) = s
                .hot_world
                .get_entity(id)
                .filter(|n| n.flags & FLAG_ALIVE != 0)
            else {
                continue;
            };
            let victim = npc.combat.map_or(0, |c| i64::from(c.target_id));
            let ours = victim != 0
                && (super::super::bot_clan_id(l, victim) == Some(a.clan)
                    || s.npc_world
                        .siege_runtime
                        .hq_by_object_id
                        .get(&(victim as u32))
                        == Some(&(a.castle, a.clan)));
            if ours {
                self.threats.push(self.guards.len())
            }
            self.guards.push(Guard {
                id,
                origin: (g.x as i32, g.y as i32, g.z as i32),
                at: (p.x as i32, p.y as i32, p.z as i32),
                victim,
                ours,
            });
        }
        for m in &a.members {
            self.formation.consider(s, m);
            if m.deployed
                && let Some(id) = m.action.npc()
                && l.by_id.get(&m.id).is_some_and(|&i| !l.bots[i].dead)
            {
                *self.claims.entry(id).or_default() += 1;
            }
        }
    }

    pub fn assign(&mut self, old: Option<u32>, new: Option<u32>) {
        if old == new {
            return;
        }
        if let Some(id) = old
            && let Some(count) = self.claims.get_mut(&id)
        {
            *count = count.saturating_sub(1);
        }
        if let Some(id) = new {
            *self.claims.entry(id).or_default() += 1;
        }
    }
    pub fn pursued(&self, id: i64) -> bool {
        self.threats.iter().any(|&i| self.guards[i].victim == id)
    }
    pub fn threatened(&self) -> bool {
        !self.threats.is_empty()
    }

    pub fn choose(
        &mut self,
        s: &mut WorldState,
        idx: usize,
        m: &Member,
        bounds: Option<[f64; 6]>,
        now: i64,
    ) -> Option<u32> {
        let b = &s.sim.living.bots[idx];
        let here = location(b);
        let current = m.action.npc();
        let pve = s.sim.living.bot_visibility.pve.get(&b.id);
        let range = reach(b, now as u64);
        let tank = b.role == "tank";
        let assignment = |id| {
            self.claims
                .get(&id)
                .copied()
                .unwrap_or(0)
                .saturating_sub(usize::from(current == Some(id)))
        };
        self.choices.clear();
        let n = if bounds.is_some() {
            self.guards.len()
        } else {
            self.threats.len()
        };
        for index in 0..n {
            let i = if bounds.is_some() {
                index
            } else {
                self.threats[index]
            };
            let g = &self.guards[i];
            if bounds.is_some_and(|bounds| !fight::in_post(g.at, bounds)) {
                continue;
            }
            let dz = here.2.abs_diff(g.at.2);
            let d = distance(here, g.at);
            let ground = dz <= 140;
            // A melee group responds to a pull. Only ranged characters can
            // counterfire on elevated posts, and only from an actual firing line.
            if (d > range && !ground)
                || (bounds.is_none() && (d > SCAN || d > range.max(350.)))
                || pve.is_some_and(|p| p.is_blacklisted(g.id, now as u64))
            {
                continue;
            }
            let count = assignment(g.id);
            let busy = count >= ASSIGNEES;
            let danger = g.ours && (!tank || g.victim != b.id);
            let rank = (
                busy,
                !danger,
                if busy { count } else { 0 },
                current != Some(g.id),
                d as u32,
                g.id,
            );
            self.choices.push((rank, i));
        }
        self.choices.sort_unstable();
        for &(_, i) in &self.choices {
            let g = &self.guards[i];
            if (here.2.abs_diff(g.at.2) <= 140 && distance(here, g.at) > range.max(100.))
                || s.geodata.has_line_of_sight(here, g.at)
            {
                return Some(g.id);
            }
        }
        None
    }
}
