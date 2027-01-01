//! Use real party rosters. Guest players and bots of other clans can stay
//! in the party, but the commander can never move them with a siege order.
use super::*;
use crate::game_server::ConnPhase;
use l2_hot_world_core::FLAG_ALIVE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Captain {
    pub id: i64,
    pub clan: i64,
    pub main: Option<u64>,
    pub at: Point,
}
pub(super) struct Group {
    pub members: orders::Roster,
    pub party: u64,
    pub leader: i64,
    pub at: Point,
    pub excluded: Vec<String>,
}

pub(super) fn bot(s: &WorldState, id: i64) -> Option<&BotState> {
    let l = &s.sim.living;
    l.bots.get(*l.by_id.get(&id)?)
}

impl Captain {
    pub fn online(s: &WorldState, conn: u64) -> Option<Self> {
        let session = s.sessions.get(&conn)?;
        let actor = session.actor.as_ref()?;
        let id = actor.char_id;
        if session.phase != ConnPhase::InWorld
            || s.char_to_conn.get(&id) != Some(&conn)
            || actor.clan_id <= 0
        {
            return None;
        }
        let p = s.hot_world.get_entity(id as u32)?;
        let main = session
            .party_id
            .filter(|&g| s.sim.parties.roster_leader(g) == Some(id));
        Some(Self {
            id,
            clan: actor.clan_id,
            main,
            at: (p.x as i32, p.y as i32, p.z as i32),
        })
    }

    pub fn groups(self, s: &WorldState) -> Vec<Group> {
        let mut groups = Vec::new();
        let reg = &s.sim.parties;
        let mut main = Group {
            members: Default::default(),
            party: self.main.unwrap_or(0),
            leader: self.id,
            at: self.at,
            excluded: Vec::new(),
        };
        if let Some(p) = self.main {
            for (party, ids) in reg.command_rosters(p) {
                let mut members = orders::Roster::default();
                for &id in ids {
                    if id == self.id || s.char_to_conn.contains_key(&id) {
                        continue;
                    }
                    let Some(b) = bot(s, id) else {
                        continue;
                    };
                    if b.clan_id != self.clan
                        || !matches!(b.activity.as_str(), "party_companion" | "siege")
                        || b.dispatched()
                    {
                        if party == p {
                            main.excluded.push(b.name.clone());
                        }
                        continue;
                    }
                    members.bots.push(id);
                    if rules::SIEGE_SUMMONS
                        .iter()
                        .any(|&skill| roster::skill(b, skill as i32).is_some())
                    {
                        members.engineers.push(id);
                    }
                }
                if party == p {
                    main.members = members;
                } else if let Some(squad) = reg.squad(party)
                    && squad.main == p
                    && squad.commander == self.id
                    && let Some(leader) = reg.roster_leader(party)
                    && members.bots.contains(&leader)
                    && let Some(b) = bot(s, leader)
                {
                    members.group = orders::Scope(squad.number);
                    members.bots.sort_by_key(|&id| id != leader);
                    groups.push(Group {
                        members,
                        party,
                        leader,
                        at: fight::location(b),
                        excluded: Vec::new(),
                    });
                }
            }
        }
        groups.push(main);
        groups.sort_unstable_by_key(|g| g.members.group);
        groups
    }
}

impl Group {
    pub fn wire(&self, s: &WorldState, action: impl Fn(i64) -> String) -> wire::Party {
        let mut members = Vec::with_capacity(self.members.bots.len() + 1);
        if self.members.group == orders::Scope::MAIN
            && let Some(actor) = s
                .char_to_conn
                .get(&self.leader)
                .and_then(|c| s.sessions.get(c))
                .and_then(|x| x.actor.as_ref())
        {
            members.push(wire::Member {
                id: self.leader,
                name: actor.name.clone(),
                at: self.at,
                alive: s
                    .hot_world
                    .get_entity(self.leader as u32)
                    .is_some_and(|e| e.flags & FLAG_ALIVE != 0),
                ..Default::default()
            });
        }
        for &id in &self.members.bots {
            if let Some(b) = bot(s, id) {
                members.push(wire::Member {
                    id,
                    name: b.name.clone(),
                    at: fight::location(b),
                    alive: !b.dead && b.hp > 0.,
                    engineer: self.members.engineers.contains(&id),
                    action: action(id),
                });
            }
        }
        wire::Party {
            key: self.members.group.key(),
            leader: members.first().map_or_else(String::new, |m| m.name.clone()),
            members,
            excluded: self.excluded.clone(),
        }
    }
}

pub(super) fn side(s: &WorldState, c: &CastleState, clan: i64) -> Option<Side> {
    let side = castle::siege_side(c, &s.npc_world.siege_runtime, clan)?;
    if side == Side::Attacker
        && s.sim
            .sieges
            .iter()
            .any(|other| other.id != c.id && other.owner_clan_id == Some(clan))
    {
        None
    } else {
        Some(side)
    }
}

pub(super) fn preferred(s: &WorldState, clan: i64, name: Option<&str>) -> u32 {
    if let Some(name) = name
        && let Some(c) = s
            .sim
            .sieges
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    {
        return c.id;
    }
    s.sim
        .sieges
        .iter()
        .filter(|c| clan > 0 && side(s, c, clan).is_some())
        .min_by_key(|c| (!c.active, c.owner_clan_id != Some(clan), c.id))
        .map_or(1, |c| c.id)
}
