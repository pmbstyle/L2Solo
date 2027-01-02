//! Keep the player's existing PartyRoster intact. Only an eligible clan
//! companion can take field duty. Autonomous parties cannot claim these IDs.
use super::super::super::living_world::{reset_bot_resolve_window, stop_bot_movement};
use super::*;
use crate::game_server::{OutboundCmd, summon};
use assembly::{Army, Member};
use orders::{Kind, Scope};

pub(in crate::game_server::bots::siege) struct Force {
    pub army: Army,
    pub(super) scope: Scope,
    pub(super) party: u64,
    pub(super) task: Option<Mission>,
    pub(super) commander: Point,
    pub(super) assembling: bool,
    pub(super) clear: clear::Watch,
    pub(super) controller: Option<i64>,
}

pub(super) struct Mission {
    pub order: orders::Order,
    pub board: Arc<targets::Board>,
}
impl Mission {
    pub fn target(&self) -> Option<&targets::Target> {
        self.board.get(&self.order.target)
    }
}

fn stop(l: &mut LivingWorld, m: &mut Member, now: i64) {
    if !m.deployed {
        return;
    }
    m.deployed = false;
    m.action = fight::Action::Wait;
    m.cast = None;
    l.bot_visibility.end_siege(m.id);
    l.bot_visibility.pve.remove(&m.id);
    let Some(&i) = l.by_id.get(&m.id) else { return };
    let b = &mut l.bots[i];
    if b.activity == "siege" {
        stop_bot_movement(b, now);
        b.activity = "party_companion".into();
        b.activity_started_ms = now;
        b.geo_snap_epoch = b.geo_snap_epoch.wrapping_add(1);
        reset_bot_resolve_window(b, now);
    }
}

fn dismiss(s: &mut WorldState, id: i64, out: &mut Vec<OutboundCmd>) {
    if let Some(npc) = s.npc_world.active_summon_for_owner(id)
        && s.npc_world
            .summons
            .get(&npc)
            .and_then(|p| p.weapon.as_ref())
            .is_some_and(|w| w.bot())
    {
        summon::unsummon_by_id(s, npc, out);
    }
}

impl LivingWorld {
    pub(in crate::game_server) fn companion(&self, id: i64) -> bool {
        self.by_id.get(&id).is_some_and(|&idx| {
            let b = &self.bots[idx];
            b.fetching() || b.activity == "party_companion" || (b.activity == "siege" && self.siege.commanded(id))
        })
    }
    pub(in crate::game_server::bots) fn leave_command(&mut self, id: i64, now: i64) {
        if !self.siege.commanded(id) {
            return;
        }
        let mut d = std::mem::take(&mut self.siege);
        if let Some(m) = d.member_mut(id) {
            stop(self, m, now);
        }
        d.assigned.remove(&id);
        d.commands.refresh_at = 0;
        self.siege = d;
    }
}

impl Force {
    /// Validate the live owner, side, group and window even between planner
    /// refreshes. A kick must invalidate an in-flight bot cast immediately.
    fn current(&self, s: &WorldState, now: i64) -> bool {
        let a = &self.army;
        let Some(conn) = s.char_to_conn.get(&a.leader) else {
            return false;
        };
        let Some(who) = Captain::online(s, *conn) else {
            return false;
        };
        let reg = &s.sim.parties;
        let Some(main) = who.main else {
            return false;
        };
        if who.clan != a.clan || now >= a.end || reg.command_main(self.party) != main {
            return false;
        }
        let Some(c) = s.sim.sieges.iter().find(|c| c.id == a.castle) else {
            return false;
        };
        if c.starts_at != a.start
            || c.ends_at != a.end
            || rosters::side(s, c, a.clan) != Some(a.side)
            || c.active == self.assembling
        {
            return false;
        }
        let Some(ids) = reg.members_of(self.party) else {
            return false;
        };
        a.members.iter().all(|m| {
            m.deployed
                && ids.contains(&m.id)
                && !s.char_to_conn.contains_key(&m.id)
                && rosters::bot(s, m.id).is_some_and(|b| {
                    b.clan_id == a.clan && b.activity == "siege" && !b.dispatched()
                })
        })
    }

    fn stand_down(&mut self, s: &mut WorldState, now: i64, out: &mut Vec<OutboundCmd>) {
        for m in &mut self.army.members {
            dismiss(s, m.id, out);
            stop(&mut s.sim.living, m, now);
            // A dismissed companion may have already returned to a personal party.
            if s.sim.parties.group_for_char(m.id).is_none()
                && let Some(&idx) = s.sim.living.by_id.get(&m.id)
            {
                let b = &mut s.sim.living.bots[idx];
                if b.activity == "party_companion" {
                    b.activity = if b.dead { "dead" } else { "hunting" }.into();
                }
            }
        }
    }

    fn compatible(&self, request: &Request) -> bool {
        let a = &self.army;
        self.party == request.party
            && self.scope == request.scope
            && a.leader == request.leader
            && a.clan == request.clan
            && a.castle == request.castle
            && a.side == request.side
            && a.start == request.start
            && a.end == request.end
            && self.assembling == request.assembling
            && self.task.as_ref().map(|v| v.order.id) == request.task.as_ref().map(|v| v.order.id)
    }
}

struct Request {
    party: u64,
    scope: Scope,
    leader: i64,
    clan: i64,
    castle: u32,
    side: Side,
    commander: Point,
    bots: Vec<i64>,
    assembling: bool,
    task: Option<Mission>,
    start: i64,
    end: i64,
}

impl Request {
    fn build(s: &WorldState, brief: &book::Brief, g: &Group, now: i64) -> Option<Self> {
        if g.members.bots.is_empty() {
            return None;
        }
        let captain = brief.captain;
        let deployed = brief.assigned(s, g);
        let castle = deployed.or_else(|| {
            s.sim
                .sieges
                .iter()
                .find(|c| {
                    !c.active
                        && c.starts_at > now
                        && c.starts_at - now <= assembly::ASSEMBLE
                        && rosters::side(s, c, captain.clan).is_some()
                        && posts::in_field(c.id, captain.at)
                })
                .map(|c| c.id)
        })?;
        let c = s.sim.sieges.iter().find(|c| c.id == castle)?;
        let side = rosters::side(s, c, captain.clan)?;
        let scope = g.members.group;
        let task = brief
            .plan(castle)
            .and_then(|p| p.assigned(scope))
            .and_then(|o| {
                Some(Mission {
                    order: o.clone(),
                    board: Arc::clone(brief.boards.get(&castle)?),
                })
            });
        let bots = g
            .members
            .bots
            .iter()
            .copied()
            .filter(|&id| {
                rosters::bot(s, id).is_some_and(|b| {
                    task.is_some()
                        || posts::in_field(castle, fight::location(b))
                        || b.activity == "siege"
                })
            })
            .collect::<Vec<_>>();
        if bots.is_empty() {
            return None;
        }
        Some(Self {
            party: g.party,
            scope,
            leader: captain.id,
            clan: captain.clan,
            castle,
            side,
            commander: captain.at,
            bots,
            assembling: deployed.is_none(),
            task,
            start: c.starts_at,
            end: c.ends_at,
        })
    }

    fn apply(
        self,
        old: Option<Force>,
        s: &mut WorldState,
        now: i64,
        out: &mut Vec<OutboundCmd>,
    ) -> Option<Force> {
        let mut force = if let Some(f) = old {
            f
        } else {
            let c = s.sim.sieges.iter().find(|c| c.id == self.castle)?;
            Force {
                army: Army::empty(campaign(c.id)?, c, self.clan, self.leader, self.side, now),
                scope: self.scope,
                party: self.party,
                task: None,
                commander: self.commander,
                assembling: self.assembling,
                clear: Default::default(),
                controller: None,
            }
        };
        force.task = self.task;
        force.commander = self.commander;
        let a = &mut force.army;
        a.members.retain_mut(|m| {
            if m.deployed && self.bots.contains(&m.id) {
                return true;
            }
            dismiss(s, m.id, out);
            stop(&mut s.sim.living, m, now);
            false
        });
        let crew = force
            .task
            .as_ref()
            .filter(|t| t.order.kind == Kind::Golem)
            .map_or([None, None], |t| [t.order.engineer, t.order.backup]);
        for &id in &self.bots {
            if a.members.iter().any(|m| m.id == id) {
                continue;
            }
            let l = &mut s.sim.living;
            let Some(&i) = l.by_id.get(&id) else {
                continue;
            };
            let b = &mut l.bots[i];
            if b.activity != "party_companion" || b.clan_id != a.clan || b.dispatched() {
                continue;
            }
            l.bot_visibility.pve.remove(&id);
            l.bot_visibility.end_siege(id);
            stop_bot_movement(b, now);
            reset_bot_resolve_window(b, now);
            b.phase = "hot".into();
            b.activity = "siege".into();
            b.activity_started_ms = now;
            b.geo_snap_epoch = b.geo_snap_epoch.wrapping_add(1);
            a.members.push(Member {
                id,
                deployed: true,
                commanded: true,
                ..Default::default()
            });
        }
        for m in &mut a.members {
            m.engineer = crew.contains(&Some(m.id));
        }
        // Crew::scan prefers the first ready engineer, or an existing cast
        // or machine from the backup. Keep the player's party order for HUD.
        a.members
            .sort_by_key(|m| crew.iter().position(|&id| id == Some(m.id)).unwrap_or(2));
        a.parties.clear();
        a.parties.push(self.bots);
        a.field = true;
        (!a.members.is_empty()).then_some(force)
    }
}

impl Director {
    pub(in crate::game_server::bots) fn commanded(&self, id: i64) -> bool {
        self.member(id).is_some_and(|m| m.deployed && m.commanded)
    }

    pub(in crate::game_server::bots::siege) fn deploy_players(
        &mut self,
        s: &mut WorldState,
        store: &Mutex<WorldStore>,
        now: i64,
        enabled: bool,
        out: &mut Vec<OutboundCmd>,
    ) {
        let has_battle = enabled
            && s.sim.sieges.iter().any(|c| {
                now < c.ends_at
                    && (c.active || c.starts_at - now <= assembly::ASSEMBLE)
                    && (!c.registrations.is_empty()
                        || c.owner_clan_id.is_some()
                        || s.npc_world.siege_runtime.former_owners.contains_key(&c.id))
            });
        if !has_battle || s.sim.parties.main_rosters().next().is_none() {
            for mut f in self.forces.drain(..) {
                f.stand_down(s, now, out);
            }
            if !self.commands.ledgers.is_empty() || self.commands.refresh_at != 0 {
                self.commands = Commands::default();
            }
            return;
        }
        if now < self.commands.refresh_at && self.forces.iter().all(|f| f.current(s, now)) {
            return;
        }
        self.commands.refresh_at = now + 750;
        let mut candidates = s
            .sim
            .parties
            .main_rosters()
            .filter_map(|(_, id)| {
                let who = Captain::online(s, *s.char_to_conn.get(&id)?)?;
                (who.main.is_some()
                    && s.sim.sieges.iter().any(|c| {
                        now < c.ends_at
                            && (c.active
                                || (c.starts_at > now
                                    && c.starts_at - now <= assembly::ASSEMBLE
                                    && posts::in_field(c.id, who.at)))
                            && rosters::side(s, c, who.clan).is_some()
                    }))
                .then_some(who)
            })
            .collect::<Vec<_>>();
        candidates.sort_unstable_by_key(|c| c.id);
        self.commands
            .ledgers
            .retain(|id, _| candidates.binary_search_by_key(id, |c| c.id).is_ok());
        let mut jobs = Vec::new();
        let mut keep = Vec::new();
        for captain in candidates {
            match self.commands.prepare(s, store, captain, None, now) {
                Ok(brief) => {
                    jobs.extend(
                        brief
                            .groups
                            .iter()
                            .filter_map(|g| Request::build(s, &brief, g, now)),
                    );
                }
                Err(book::LEADER) => (),
                Err(_) => {
                    // A busy checkpoint must not cancel a paid deployment.
                    // Hold the last valid order only through the review grace.
                    if self
                        .commands
                        .ledgers
                        .get(&captain.id)
                        .is_some_and(|l| l.clan == captain.clan && now < l.review + 2000)
                    {
                        keep.push(captain.id);
                    }
                    self.commands.refresh_at = now + 250;
                }
            }
        }
        let mut before = std::mem::take(&mut self.forces);
        let mut work = Vec::with_capacity(jobs.len());
        for job in jobs {
            let existing = before
                .iter()
                .position(|f| f.compatible(&job))
                .map(|i| before.swap_remove(i));
            work.push((job, existing));
        }
        // Release all previous owners first, including a group that moved
        // between castles, so it can never be fielded twice in one tick.
        for mut old in before {
            if keep.contains(&old.army.leader) && old.current(s, now) {
                self.forces.push(old);
            } else {
                old.stand_down(s, now, out);
            }
        }
        for (job, old) in work {
            if let Some(force) = job.apply(old, s, now, out) {
                self.forces.push(force);
            }
        }
    }
}
