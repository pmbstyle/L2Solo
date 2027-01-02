//! One combat snapshot per strategic tick. Only assigned fighters and live
//! sessions participate. Cold population size doesn't enter target selection.
use super::*;
use crate::game_server::{ConnPhase, toggle_skills};
use castle::SiegeFaction as Side;
use fight::distance;
use l2_bot_ops_core::bot_roles::{ActorRoleInput, infer_role};
use l2_hot_world_core::FLAG_ALIVE;

#[derive(Clone, Copy)]
pub(super) struct Actor {
    pub id: i64,
    pub cid: u32,
    pub clan: i64,
    pub side: Side,
    pub at: Point,
    pub cast: u32,
    pub focus: Option<i64>,
    pub priority: u8,
    pub vitality: u32,
}
impl Actor {
    pub fn opposes(&self, clan: i64, side: Side) -> bool {
        self.clan != clan && (self.side == Side::Attacker || side == Side::Attacker)
    }
}

#[derive(Default)]
pub(super) struct Field {
    pub actors: Vec<Actor>,
    pub claims: HashMap<(i64, i64), usize>,
}

impl Field {
    fn watch(
        &mut self,
        w: &LoadedWorldData,
        s: &WorldState,
        id: i64,
        clan: i64,
        role: ActorRoleInput,
        cast: u32,
        focus: Option<i64>,
    ) {
        if clan <= 0 {
            return;
        }
        let Some(p) = s.hot_world.get_entity(id as u32) else {
            return;
        };
        if p.flags & FLAG_ALIVE == 0 || p.hp <= 0. {
            return;
        }
        let (x, y, z) = (f64::from(p.x), f64::from(p.y), f64::from(p.z));
        let Some((cid, side)) = castle::active_siege_participant(s, clan, x, y, z) else {
            return;
        };
        if w.zones.is_in_peace_zone(x, y, Some(z.round() as i32)) {
            return;
        }
        let priority = match infer_role(&role) {
            "healer" => 3,
            "buffer" => 2,
            "mage" => 1,
            _ => 0,
        };
        self.actors.push(Actor {
            id,
            clan,
            cid,
            side,
            priority,
            cast,
            focus,
            at: (p.x as i32, p.y as i32, p.z as i32),
            vitality: (p.hp + p.cp) as u32,
        });
        if let Some(enemy) = focus {
            *self.claims.entry((clan, enemy)).or_default() += 1;
        }
    }

    pub fn assign(&mut self, clan: i64, old: Option<i64>, new: Option<i64>) {
        if old == new {
            return;
        }
        if let Some(count) = old.and_then(|id| self.claims.get_mut(&(clan, id))) {
            *count = count.saturating_sub(1)
        }
        if let Some(id) = new {
            *self.claims.entry((clan, id)).or_default() += 1
        }
    }

    pub fn sweep(&self, s: &WorldState, cid: u32, clan: i64, home: Point) -> Option<Point> {
        s.npc_world
            .siege_runtime
            .hqs
            .iter()
            .filter(|&(&(c, id), h)| c == cid && id != clan && !h.alive)
            .filter_map(|(&(_, owner), h)| {
                let p = (h.x as i32, h.y as i32, h.z as i32);
                self.actors
                    .iter()
                    .any(|a| a.cid == cid && a.clan == owner && distance(a.at, p) <= 550.)
                    .then_some((p, owner))
            })
            .min_by_key(|&(p, id)| (distance(p, home) as u32, id))
            .map(|v| v.0)
    }
}

impl Director {
    pub fn observe(&mut self, w: &LoadedWorldData, s: &WorldState) {
        let f = &mut self.field;
        f.actors.clear();
        f.claims.clear();
        if self.assigned.is_empty() || !s.sim.sieges.iter().any(|c| c.active) {
            return;
        }
        let l = &s.sim.living;
        for a in self
            .armies
            .iter()
            .chain(self.forces.iter().map(|f| &f.army))
        {
            for m in &a.members {
                if !m.deployed {
                    continue;
                }
                let Some(&i) = l.by_id.get(&m.id) else {
                    continue;
                };
                let b = &l.bots[i];
                if b.dead || b.activity != "siege" || s.char_to_conn.contains_key(&m.id) {
                    continue;
                }
                f.watch(
                    w,
                    s,
                    b.id,
                    b.clan_id,
                    roster::role(b),
                    m.cast.map_or(0, |c| c.skill),
                    l.bot_visibility.focus(b.id),
                );
            }
        }
        for session in s.sessions.values() {
            if session.phase != ConnPhase::InWorld || toggle_skills::is_fake_dead(session) {
                continue;
            }
            let Some(a) = session.actor.as_ref() else {
                continue;
            };
            let cast = session.combat.active_cast;
            let target = cast
                .map(|c| i64::from(c.target_id))
                .or_else(|| session.target_id.map(i64::from));
            f.watch(
                w,
                s,
                a.char_id,
                a.clan_id,
                ActorRoleInput {
                    class_id: Some(a.class_id.into()),
                    level: Some(a.level.into()),
                    bot_character_id: None,
                },
                cast.map_or(0, |c| c.skill_id),
                target,
            );
        }
    }
}
