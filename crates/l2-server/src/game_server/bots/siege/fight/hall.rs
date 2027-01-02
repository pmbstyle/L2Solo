//! Role changes in BotAssault.coverSeal. A depleted company always keeps a
//! fighter on the final guard before posting an escort or a teleport watch.
use super::*;

#[derive(Default)]
pub(super) struct Escort {
    lead: Option<Point>,
    healer: Option<(i64, Point)>,
    wing: Option<usize>,
    finisher: bool,
    spare: bool,
}

impl Escort {
    pub fn new(s: &WorldState, army: &Army) -> Self {
        let l = &s.sim.living;
        let Some(leader) = army.members.iter().find(|m| m.id == army.leader) else {
            return Self::default();
        };
        let actor = |m: &Member| {
            l.by_id
                .get(&m.id)
                .and_then(|&i| l.bots.get(i))
                .filter(|b| m.deployed && !b.dead)
        };
        let Some(lead) = actor(leader) else {
            return Self::default();
        };
        let mut plan = Self {
            lead: Some(location(lead)),
            ..Self::default()
        };
        // Prefer a dedicated healer, otherwise another member who actually
        // learned a non-self heal. Never reserve the engraving clan lord.
        for m in army
            .members
            .iter()
            .filter(|m| m.id != leader.id && m.party == leader.party)
        {
            let Some(b) = actor(m) else { continue };
            if l2_bot_ops_core::bot_roles::is_healer(&roster::role(b)) {
                plan.healer = Some((m.id, location(b)));
                break;
            }
            if plan.healer.is_none()
                && b.profile
                    .as_ref()
                    .is_some_and(|p| p.tactics.restores.iter().any(|a| !a.self_only && !a.mana))
            {
                plan.healer = Some((m.id, location(b)))
            }
        }
        plan.wing = army
            .members
            .iter()
            .filter(|m| m.party != leader.party && actor(m).is_some())
            .map(|m| m.party)
            .min();
        for m in &army.members {
            if m.id == leader.id || plan.medic(m.id) || actor(m).is_none() {
                continue;
            }
            plan.finisher = true;
            plan.spare |= Some(m.party) != plan.wing;
        }
        plan
    }
    fn medic(&self, id: i64) -> bool {
        self.healer.is_some_and(|(member, _)| member == id)
    }
    fn watch(&self, party: usize, remaining: usize) -> bool {
        Some(party) == self.wing && (remaining == 0 || (remaining <= 2 && self.spare))
    }
}

fn post(here: Point, to: Point, gap: f64) -> Order {
    if distance(here, to) <= gap {
        Order::Act(Action::Wait)
    } else {
        Order::Move(to)
    }
}

impl Battle<'_> {
    pub(super) fn clear_hall(
        &mut self,
        s: &mut WorldState,
        idx: usize,
        m: &mut Member,
        room: goals::Hall,
        now: i64,
    ) -> Option<Order> {
        let Some(art) = goals::artifact(s, self.castle, room.npc) else {
            return Some(Order::Act(Action::Wait));
        };
        if art.seal_owner_clan_id == self.clan {
            m.seal_wait = None;
            return None;
        }
        let artifact = (art.x as i32, art.y as i32, art.z as i32);
        let id = art.object_id;
        let here = location(&s.sim.living.bots[idx]);
        let (remaining, target) = self.screen.in_hall(s, room, self.teleport_room, m.id, now);
        let leader = m.id == self.lead;
        let escort = &self.escort;
        if let Some(at) = room.teleport
            && escort.watch(m.party, remaining)
        {
            return Some(post(here, formation(at, m.id, 32), 100.));
        }
        if remaining > 0 {
            m.seal_wait = None;
            if remaining <= 2 && escort.finisher && (leader || escort.medic(m.id)) {
                return Some(post(here, room.point, 32.));
            }
            if escort.medic(m.id)
                && let Some(at) = escort.lead
                && escort.finisher
            {
                let gap = if s.geodata.has_line_of_sight(here, at) {
                    160.
                } else {
                    24.
                };
                return Some(post(here, at, gap));
            }
            let Some((target, at)) = target else {
                // Re-evaluate the firing line on the raised altar or
                // protect the lord there while the ranged squad fires.
                return Some(post(here, room.point, 32.));
            };
            // Keep long routes on the worker. A 1,500-node combat pursuit
            // through a different floor only blacklists successive guards.
            if distance(here, room.point) > 1050.
                || (distance(here, at) > 350.
                    && distance(here, room.cover) > 160.
                    && !s.geodata.has_line_of_sight(here, at))
            {
                return Some(Order::Move(room.cover));
            }
            return Some(Order::Act(Action::Npc(target)));
        }
        if !leader {
            if m.party == self.command
                && let Some(at) = escort.lead
            {
                let gap = if s.geodata.has_line_of_sight(here, at) {
                    160.
                } else {
                    24.
                };
                return Some(post(here, at, gap));
            }
            let at = if room.entrances.is_empty() || m.party == self.command {
                room.cover
            } else {
                let slot = m.party - usize::from(m.party > self.command);
                pos(room.entrances[slot % room.entrances.len()])
            };
            return Some(post(here, formation(at, m.id, 56), 120.));
        }
        if distance(here, artifact) > rules::SEAL_OF_RULER_MAX_DISTANCE as f64
            || !s.geodata.has_line_of_sight(here, artifact)
        {
            return Some(Order::Move(room.point));
        }
        if let Some((_, healer)) = escort.healer
            && distance(healer, here) > 250.
        {
            let since = match m.seal_wait {
                Some((target, since)) if target == id => since,
                _ => {
                    m.seal_wait = Some((id, now));
                    now
                }
            };
            if now.saturating_sub(since) < 12_000 {
                return Some(Order::Act(Action::Wait));
            }
        }
        Some(Order::Act(Action::Seal(id)))
    }
}
