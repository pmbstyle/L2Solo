//! Coordinate one tank at each defended approach. Everyone else waits at
//! the muster point, then holds at the rally point for the actual pull.
//! A post without a viable pull falls back to the normal guard fight.
use super::*;
use fight::{Action, Order, formation};
use goals::pos;
use l2_siege_core::campaign::Defense;

#[derive(Clone, Copy)]
struct Tank {
    id: i64,
    at: Point,
    range: f64,
    progress: usize,
}

#[derive(Clone, Copy)]
struct Pull {
    tank: Tank,
    at: Point,
    target: u32,
}

#[derive(Default)]
pub(super) struct Formation {
    candidates: Vec<Tank>,
    pulls: Vec<(usize, Option<Pull>)>,
}

impl Formation {
    pub(super) fn reset(&mut self) {
        self.candidates.clear();
        self.pulls.clear();
    }
    pub(super) fn consider(&mut self, s: &WorldState, m: &Member) {
        let Some(b) = s
            .sim
            .living
            .by_id
            .get(&m.id)
            .and_then(|&i| s.sim.living.bots.get(i))
        else {
            return;
        };
        if b.dead || b.role != "tank" || !m.deployed || m.engineer || !m.gathered || b.hp <= 0. {
            return;
        }
        let Some(aggro) = b
            .profile
            .as_ref()
            .and_then(|p| p.tactics.aggression.as_deref())
        else {
            return;
        };
        if b.mp < b.max_mp * 0.08 + aggro.skill.mp_cost || aggro.skill.range <= 32. {
            return;
        }
        self.candidates.push(Tank {
            id: b.id,
            at: location(b),
            range: aggro.skill.range - 32.,
            progress: m.progress,
        });
    }

    fn plan(
        &self,
        s: &mut WorldState,
        step: usize,
        d: &Defense,
        guards: &[Guard],
        now: i64,
    ) -> Option<Pull> {
        let muster = pos(d.muster);
        let rally = pos(d.rally);
        let mut chosen = None;
        let mut best = (true, u32::MAX, i64::MAX);
        for &tank in &self.candidates {
            if tank.progress > step || step - tank.progress > 1 || distance(tank.at, rally) > 1150.
            {
                continue;
            }
            for point in std::iter::once(d.point).chain(d.flanks.iter().copied()) {
                let at = pos(point);
                let rank = (
                    distance(tank.at, at) > 80.,
                    distance(tank.at, at) as u32,
                    tank.id,
                );
                if rank >= best {
                    continue;
                }
                if let Some(target) = guards
                    .iter()
                    .filter(|g| {
                        !g.ours
                            && fight::in_post(g.origin, d.bounds)
                            && distance(g.at, muster) < 1300.
                            && f64::from(g.at.0 - at.0).hypot(f64::from(g.at.1 - at.1))
                                <= tank.range
                            && !s
                                .sim
                                .living
                                .bot_visibility
                                .pve
                                .get(&tank.id)
                                .is_some_and(|p| p.is_blacklisted(g.id, now as u64))
                            && s.geodata.has_line_of_sight(at, g.at)
                            && (distance(tank.at, at) > 40.
                                || s.geodata.has_line_of_sight(tank.at, g.at))
                    })
                    .min_by_key(|g| (distance(g.at, at) as u32, g.id))
                {
                    chosen = Some(Pull {
                        tank,
                        at,
                        target: target.id,
                    });
                    best = rank;
                }
            }
        }
        chosen
    }
}

impl Screen {
    pub(in crate::game_server::bots::siege) fn clear_approach(
        &mut self,
        s: &mut WorldState,
        idx: usize,
        m: &Member,
        d: &Defense,
        now: i64,
    ) -> Option<Order> {
        let pull = if let Some((_, pull)) = self
            .formation
            .pulls
            .iter()
            .find(|(step, _)| *step == m.progress)
        {
            *pull
        } else {
            let plan = self.formation.plan(s, m.progress, d, &self.guards, now);
            self.formation.pulls.push((m.progress, plan));
            plan
        };
        let here = location(&s.sim.living.bots[idx]);
        if let Some(plan) = pull {
            if m.id == plan.tank.id {
                if distance(here, plan.at) > 40. {
                    return Some(Order::Move(plan.at));
                }
                let b = &s.sim.living.bots[idx];
                if let Some(a) = b
                    .profile
                    .as_ref()
                    .and_then(|p| p.tactics.aggression.as_deref())
                    && b.buffs.available(a.skill.skill_id, now as u64)
                    && !s
                        .sim
                        .living
                        .bot_visibility
                        .pve
                        .get(&m.id)
                        .is_some_and(|p| p.is_blacklisted(plan.target, now as u64))
                    && let Some(e) = s.hot_world.get_entity(plan.target)
                    && f64::from(here.0 - e.x as i32).hypot(f64::from(here.1 - e.y as i32))
                        <= a.skill.range
                    && s.geodata
                        .has_line_of_sight(here, (e.x as i32, e.y as i32, e.z as i32))
                {
                    return Some(Order::Act(Action::Npc(plan.target)));
                }
                return Some(Order::Act(Action::Wait));
            }
            let anchor = if distance(plan.at, plan.tank.at) > 80. {
                pos(d.muster)
            } else {
                pos(d.rally)
            };
            let at = formation(anchor, m.id, 20);
            return Some(if distance(here, at) > 90. {
                Order::Move(at)
            } else {
                Order::Act(Action::Wait)
            });
        }
        let guard = self.choose(s, idx, m, Some(d.bounds), now)?;
        if distance(here, pos(d.point)) > 800. {
            return Some(Order::Move(formation(pos(d.rally), m.id, 20)));
        }
        Some(Order::Act(Action::Npc(guard)))
    }
}
