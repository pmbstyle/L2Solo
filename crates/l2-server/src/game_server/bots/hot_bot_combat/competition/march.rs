//! A hold is a short movement order. A decision is a longer-lived answer
//! for exactly two rosters, a monster and its owner. Neither survives
//! replacement of the participants or a change of ownership.
use super::*;
use crate::game_server::bots::bot_visibility::threats::encounter::escape;
use std::sync::Arc;
const WAIT: u64 = 15_000;
type Point = (i32, i32, i32);

pub(in crate::game_server::bots) struct Team {
    pub ids: Box<[i64]>,
    party: Option<String>,
}
impl Team {
    pub fn read(s: &WorldState, id: i64) -> Option<Self> {
        let l = &s.sim.living;
        let b = &l.bots[*l.by_id.get(&id)?];
        let ids: Box<[i64]> = if b.party_id.is_some() {
            let ids = l.hunting_party(id)?;
            if !(2..=9).contains(&ids.len())
                || !ids.contains(&id)
                || ids.iter().enumerate().any(|(i, k)| ids[..i].contains(k))
            {
                return None;
            }
            ids.into()
        } else {
            Box::new([id])
        };
        let t = Self {
            ids,
            party: b.party_id.clone(),
        };
        t.current(s).then_some(t)
    }
    pub fn current(&self, s: &WorldState) -> bool {
        access::same_team(s, &self.ids, self.party.as_deref())
    }
    pub fn free(&self, s: &WorldState, now: u64) -> bool {
        self.ids.iter().all(|&id| {
            access::free(s, id, now)
                && s.sim
                    .living
                    .bot_visibility
                    .pve
                    .get(&id)
                    .is_some_and(|p| !p.resting)
        })
    }
    pub fn incoming(&self, s: &WorldState) -> bool {
        self.ids.iter().any(|id| {
            s.sim.living.bot_visibility.pve.get(id).is_none_or(|p| {
                p.under_attack
                    || p.casting()
                    || p.last_attacker.is_some_and(|n| field::contact(s, n, *id))
            })
        })
    }
}

pub(super) struct Decision {
    pub a: Team,
    pub b: Team,
    pub npc: u32,
    pub owner: i64,
    pub sequence: u64,
    pub consent: bool,
    pub until: u64,
}
#[derive(Clone)]
struct Hold {
    order: Arc<Decision>,
    until: u64,
    route: Option<escape::Route>,
}

#[derive(Default, Clone)]
pub(in crate::game_server::bots::hot_bot_combat) struct Pause {
    pub(super) next: u64,
    previous: Option<Arc<Decision>>,
    hold: Option<Hold>,
    avoid: Option<(Point, u64)>,
}
impl Pause {
    pub(super) fn permits(&self, s: &WorldState, npc: u32, claim: Claim, now: u64) -> Option<bool> {
        let d = self.previous.as_deref()?;
        (now < d.until
            && d.npc == npc
            && d.owner == claim.owner
            && d.sequence == claim.sequence
            && d.a.current(s)
            && d.b.current(s))
        .then_some(d.consent)
    }
    pub(super) fn avoiding(&self, s: &WorldState, npc: u32, now: u64) -> bool {
        let Some(((x, y, z), until)) = self.avoid else {
            return false;
        };
        now < until
            && s.hot_world.get_entity(npc).is_some_and(|m| {
                (m.x - x as f32).hypot(m.y - y as f32) < 1000. && (m.z - z as f32).abs() < 500.
            })
    }
    pub(super) fn holding(&self, now: u64) -> bool {
        self.hold.as_ref().is_some_and(|v| now < v.until)
    }
}

fn pause(s: &mut WorldState, id: i64) -> &mut Pause {
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .expect("visible bot has PvE state")
        .dispute
        .get_or_insert_with(Default::default)
}

pub(super) fn remember(s: &mut WorldState, d: &Arc<Decision>) {
    for &id in &d.a.ids {
        let p = pause(s, id);
        p.next = d.until;
        p.previous = Some(Arc::clone(d));
    }
    for &id in &d.b.ids {
        pause(s, id).next = d.until;
    }
}

pub(super) fn wait(
    s: &mut WorldState,
    d: Arc<Decision>,
    now: u64,
    brief: bool,
    routes: Option<Vec<escape::Route>>,
    out: &mut Vec<OutboundCmd>,
) {
    let mut paths = routes.map(Vec::into_iter);
    let avoided = if paths.is_some() {
        s.hot_world
            .get_entity(d.npc)
            .map(|n| (support::point(&n), d.until))
    } else {
        None
    };
    for &id in &d.a.ids {
        defense::stop(s, id, now, out);
        let p = s.sim.living.bot_visibility.pve.get_mut(&id).expect("visible bot has PvE state");
        p.clear_target();
        let p = pause(s, id);
        if avoided.is_some() {
            p.avoid = avoided;
        }
        p.hold = Some(Hold {
            order: Arc::clone(&d),
            until: now.saturating_add(if brief { 1000 } else { WAIT }),
            route: paths.as_mut().and_then(Iterator::next),
        });
    }
}

pub(super) fn withdraw(
    s: &mut WorldState,
    d: &Decision,
    now: u64,
    budget: &mut BotPveBudget,
) -> Option<Vec<escape::Route>> {
    defense::Budget::borrowing_paths(budget, |shared| {
        d.a.ids
            .iter()
            .map(|&id| {
                let i = s.sim.living.by_id[&id];
                if !defense::may_move(s, i, now) {
                    return None;
                }
                escape::withdraw(s, id, d.owner, now, shared)
            })
            .collect()
    })
}

pub(in crate::game_server::bots::hot_bot_combat) fn tick(
    s: &mut WorldState,
    id: i64,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(p) = s.sim.living.bot_visibility.pve.get_mut(&id) else {
        return false;
    };
    let Some(state) = &mut p.dispute else {
        return false;
    };
    let Some(hold) = state.hold.as_ref() else {
        if now >= state.next && state.avoid.is_none_or(|(_, t)| now >= t) {
            p.dispute = None;
        }
        return false;
    };
    let order = Arc::clone(&hold.order);
    let team = &order.a;
    if now >= hold.until || !team.current(s) || team.incoming(s) || !team.free(s, now) {
        for member in &team.ids {
            if let Some(p) = s
                .sim
                .living
                .bot_visibility
                .pve
                .get_mut(member)
                .and_then(|p| p.dispute.as_deref_mut())
                && p.hold
                    .as_ref()
                    .is_some_and(|h| Arc::ptr_eq(&h.order, &order))
                && let Some(h) = p.hold.take()
                && h.route.is_some()
            {
                defense::stop(s, *member, now, out);
            }
        }
        return false;
    }
    let h = pause(s, id).hold.as_mut().expect("march hold is active");
    if let Some(mut route) = h.route.take() {
        let slot = s.sim.living.by_id[&id];
        if defense::may_move(s, slot, now) && route.step(s, id, now, out) {
            pause(s, id).hold.as_mut().expect("march hold is active").route = Some(route);
        } else {
            defense::stop(s, id, now, out);
        }
    }
    true
}
