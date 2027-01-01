//! Keep the command and golem teams on the breach. Recall a mobile
//! squad when the camp is hit, and a second one when it is outnumbered.
use super::*;
use assembly::{Army, Member};
use castle::SiegeFaction as Side;
use fight::{distance, location};
use opposition::Field;

#[derive(Clone, Copy, Default)]
pub(super) struct Relief {
    second: Option<(usize, i64)>,
    respond: Option<usize>,
    lone: bool,
    pub post: Option<Point>,
}

impl Relief {
    pub fn guard(self, m: &Member) -> Option<Point> {
        let assigned = self.second.is_some_and(|v| v.0 == m.party)
            || self.respond == Some(m.party)
            || self.lone && !m.engineer;
        self.post.filter(|_| assigned)
    }
}

impl Army {
    fn mobile(&self, n: usize) -> bool {
        !self.parties[n].contains(&self.leader)
            && !self.members.iter().any(|m| m.party == n && m.engineer)
    }

    pub fn relief(
        &mut self,
        s: &WorldState,
        field: &Field,
        now: i64,
        breach: bool,
        raiding: bool,
    ) -> Relief {
        let Some(h) = s
            .npc_world
            .siege_runtime
            .hqs
            .get(&(self.castle, self.clan))
            .filter(|h| h.alive && !raiding)
        else {
            self.relief = Relief::default();
            return self.relief;
        };
        let post = (h.x as i32, h.y as i32, h.z as i32);
        let count = self.parties.len();
        let mut o = Relief {
            post: Some(post),
            second: self.relief.second.filter(|&(_, until)| now < until),
            ..Default::default()
        };
        let recent = h.hit_at.map_or(i64::MAX, |hit| now.saturating_sub(hit));
        let raiders = (0..count).filter(|&i| self.mobile(i)).max_by_key(|&i| {
            (
                self.members
                    .iter()
                    .filter(|m| m.party == i)
                    .all(|m| m.reserve),
                self.parties[i].len(),
                std::cmp::Reverse(i),
            )
        });
        if !breach && recent <= 20_000 {
            match count {
                1 => o.lone = true,
                2 => {
                    let primary = self
                        .members
                        .iter()
                        .find(|m| m.engineer)
                        .map_or(self.leader, |m| m.id);
                    o.respond = self.parties.iter().position(|g| !g.contains(&primary));
                }
                _ => o.respond = raiders,
            }
        }
        if count >= 3 {
            let enemies = field
                .actors
                .iter()
                .filter(|t| {
                    t.cid == self.castle
                        && t.opposes(self.clan, Side::Attacker)
                        && distance(post, t.at) <= 1050.
                })
                .count();
            if enemies >= 2 {
                let l = &s.sim.living;
                let mut losses = 0;
                let mut ready = 0;
                for m in self.members.iter().filter(|m| m.deployed) {
                    let Some(&i) = l.by_id.get(&m.id) else {
                        continue;
                    };
                    let b = &l.bots[i];
                    if distance(post, location(b)) <= 1050. {
                        losses += usize::from(b.dead);
                        ready += usize::from(!b.dead && b.hp >= 0.35 * b.max_hp)
                    }
                }
                if (recent <= 12_000 || losses >= 2) && enemies >= ready {
                    let second = (0..count)
                        .filter(|&i| Some(i) != raiders && self.mobile(i))
                        .filter_map(|i| {
                            let mut nearest = f64::INFINITY;
                            let mut living = 0;
                            for id in &self.parties[i] {
                                let Some(&slot) = l.by_id.get(id) else {
                                    continue;
                                };
                                let b = &l.bots[slot];
                                if b.dead || b.activity != "siege" {
                                    continue;
                                }
                                nearest = nearest.min(distance(post, location(b)));
                                living += 1usize;
                            }
                            let current = o.second.is_some_and(|p| p.0 == i);
                            (living > 0 && (current || nearest > 500.)).then_some((
                                !current,
                                std::cmp::Reverse(living),
                                nearest as u32,
                                i,
                            ))
                        })
                        .min()
                        .map(|r| r.3);
                    o.second = second.map(|i| (i, now + 30_000));
                }
            }
        }
        self.relief = o;
        o
    }
}
