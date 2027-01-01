//! Formation exists only inside the preparation window. The engine keeps
//! player groups, stores, quests, and already committed actions authoritative.
use super::super::living_world::{is_seated_bot, reset_bot_resolve_window, stop_bot_movement};
use super::*;
use castle::{SiegeFaction as Side, SiegeRuntimeState};
use l2_siege_core::readiness::RosterPlan;

const PREPARE: i64 = 120 * 60_000;
pub(super) const ASSEMBLE: i64 = 20 * 60_000;

#[derive(Default)]
pub(super) struct Member {
    pub id: i64,
    pub commanded: bool,
    pub status: &'static str,
    pub party: usize,
    pub engineer: bool,
    pub reserve: bool,
    pub deployed: bool,
    pub action: fight::Action,
    pub progress: usize,
    pub cast: Option<skills::Cast>,
    pub gathered: bool,
    pub journey: travel::Journey,
    pub flag_tried: bool,
    pub seal_wait: Option<(u32, i64)>,
}

pub(super) struct Army {
    pub castle: u32,
    pub clan: i64,
    pub leader: i64,
    pub side: Side,
    pub start: i64,
    pub end: i64,
    pub members: Vec<Member>,
    pub parties: Vec<Vec<i64>>,
    clan_members: Vec<i64>,
    pub route: &'static Campaign,
    pub review: i64,
    pub supply_cursor: usize,
    pub next_supply: i64,
    pub field: bool,
    pub march: goals::Route,
    pub breach: engine::Breach,
    pub roads: travel::Roads,
    pub site_retry: i64,
    pub screen: screen::Screen,
    pub watch: retreat::Watch,
    pub garrison: defense::Garrison,
    pub relief: relief::Relief,
    pub departed: bool,
}

fn side(c: &CastleState, r: &SiegeRuntimeState, clan: i64, now: i64) -> Option<Side> {
    if now >= c.ends_at || c.starts_at.saturating_sub(now) > PREPARE {
        return None;
    }
    if !c.active && !c.registrations.iter().any(|r| r.1 == "attacker") {
        return None;
    }
    let result = castle::siege_side(c, r, clan)?;
    if result == Side::Defender
        && (c.starts_at.saturating_sub(now) > ASSEMBLE
            || (!c.registrations.iter().any(|(_, s)| s == "attacker")
                && r.former_owners.get(&c.id).is_none_or(Vec::is_empty)
                && !r
                    .original_owners
                    .get(&c.id)
                    .is_some_and(|&owner| owner != clan)))
    {
        return None;
    }
    Some(result)
}

impl Army {
    fn new(
        route: &'static Campaign,
        clan: &SimClan,
        c: &CastleState,
        side: Side,
        plan: RosterPlan,
        now: i64,
    ) -> Self {
        let parties: Vec<Vec<i64>> = plan
            .parties
            .iter()
            .map(|g| g.iter().copied().map(i64::from).collect())
            .collect();
        let members = parties
            .iter()
            .enumerate()
            .flat_map(|(party, g)| g.iter().map(move |&id| (party, id)))
            .map(|(party, id)| Member {
                id,
                party,
                engineer: plan.engineers.contains(&(id as i32)),
                reserve: plan.reserve.contains(&(id as i32)),
                ..Default::default()
            })
            .collect();
        Self {
            members,
            parties,
            clan_members: clan.members.clone(),
            ..Self::empty(route, c, clan.id, clan.leader_id, side, now)
        }
    }
    pub(super) fn empty(
        route: &'static Campaign,
        c: &CastleState,
        clan: i64,
        leader: i64,
        side: Side,
        now: i64,
    ) -> Self {
        Self {
            castle: c.id,
            clan,
            leader,
            side,
            start: c.starts_at,
            end: c.ends_at,
            members: Vec::new(),
            parties: Vec::new(),
            clan_members: Vec::new(),
            route,
            review: now + 30_000,
            supply_cursor: 0,
            next_supply: now,
            field: false,
            march: Default::default(),
            breach: Default::default(),
            roads: Default::default(),
            site_retry: 0,
            screen: Default::default(),
            watch: Default::default(),
            garrison: Default::default(),
            relief: Default::default(),
            departed: false,
        }
    }

    fn valid(&self, state: &WorldState, now: i64) -> bool {
        let Some(c) = state.sim.sieges.iter().find(|c| c.id == self.castle) else {
            return false;
        };
        if c.ends_at != self.end
            || c.starts_at != self.start
            || side(c, &state.npc_world.siege_runtime, self.clan, now).is_none()
        {
            return false;
        }
        if state
            .sim
            .sieges
            .iter()
            .any(|s| s.id != self.castle && s.owner_clan_id == Some(self.clan))
        {
            return false;
        }
        state
            .sim
            .living
            .clans
            .iter()
            .find(|cl| cl.id == self.clan)
            .is_some_and(|cl| {
                cl.leader_id == self.leader
                    && (self.side == Side::Defender || cl.level >= rules::MIN_CLAN_LEVEL)
                    && cl.members == self.clan_members
            })
    }

    fn muster(&mut self, s: &mut WorldState, now: i64) {
        if self.start.saturating_sub(now) > ASSEMBLE {
            return;
        }
        let l = &mut s.sim.living;
        for member in &mut self.members {
            let Some(&i) = l.by_id.get(&member.id) else {
                continue;
            };
            let b = &l.bots[i];
            if s.char_to_conn.contains_key(&b.id) || b.clan_id != self.clan {
                if member.deployed {
                    release(l, member, now)
                }
                continue;
            }
            if member.deployed {
                if b.activity == "siege" {
                    continue;
                }
                member.deployed = false;
            }
            if b.dead
                || b.errand.is_some()
                || b.courier.is_some()
                || b.ambition.is_some()
                || b.war_patrol()
                || !matches!(b.activity.as_str(), "hunting" | "resting" | "idle")
                || b.observing_raid.is_some()
                || is_seated_bot(b)
                || l.bot_visibility.is_retaliating(b.id)
                || l.bot_visibility.is_pve_active(b.id)
                || l.services.booked(b.id)
                || s.sim.parties.group_for_char(b.id).is_some()
                || b.party_id.is_some() && l.hunting_party(b.id).is_none()
            {
                continue;
            }
            l.detach_bot_from_party(i);
            let b = &mut l.bots[i];
            reset_bot_resolve_window(b, now);
            stop_bot_movement(b, now);
            b.activity = "siege".into();
            b.activity_started_ms = now;
            b.phase = "hot".into();
            b.needs_geo_snap = true;
            b.geo_snap_epoch = b.geo_snap_epoch.wrapping_add(1);
            member.deployed = true;
        }
        if !self.field && self.members.iter().any(|m| m.deployed) {
            self.field = true;
            l.push_event(
                "siege",
                format!(
                    "Clan {} mustered at {} as {:?}",
                    self.clan,
                    castle::castle_name(self.castle),
                    self.side
                ),
                now,
                5,
            );
        }
    }
}

fn release(l: &mut LivingWorld, m: &mut Member, now: i64) {
    if !m.deployed {
        return;
    }
    m.deployed = false;
    l.bot_visibility.end_siege(m.id);
    m.action = fight::Action::Wait;
    m.cast = None;
    m.gathered = false;
    m.journey = Default::default();
    m.progress = 0;
    m.seal_wait = None;
    let Some(&i) = l.by_id.get(&m.id) else { return };
    let b = &mut l.bots[i];
    if b.activity != "siege" {
        return;
    }
    stop_bot_movement(b, now);
    b.activity = if b.dead { "dead" } else { "hunting" }.into();
    b.activity_started_ms = now;
    b.geo_snap_epoch = b.geo_snap_epoch.wrapping_add(1);
    reset_bot_resolve_window(b, now);
    l.bot_visibility.pve.remove(&b.id);
}

impl Director {
    pub fn fielding(&self) -> bool {
        !self.assigned.is_empty()
    }
    pub fn group(&self, id: i64) -> Option<&[i64]> {
        let &(army, slot) = self.assigned.get(&id)?;
        let a = self.army(army)?;
        a.parties.get(a.members.get(slot)?.party).map(Vec::as_slice)
    }
    pub(super) fn reindex(&mut self) {
        self.assigned.clear();
        for (idx, a) in self
            .armies
            .iter()
            .chain(self.forces.iter().map(|f| &f.army))
            .enumerate()
        {
            for (slot, m) in a.members.iter().enumerate() {
                if m.deployed {
                    self.assigned.insert(m.id, (idx, slot));
                }
            }
        }
    }
    pub(super) fn reconcile(
        &mut self,
        w: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        s: &mut WorldState,
        now: i64,
        enabled: bool,
    ) {
        if self.armies.is_empty() && !enabled {
            return;
        }
        self.retry.retain(|_, deadline| now < *deadline);
        let mut i = 0;
        while i < self.armies.len() {
            let a = &mut self.armies[i];
            let mut valid = enabled && a.valid(s, now);
            if valid
                && now >= a.review
                && let Ok(db) = store.try_lock()
            {
                valid = s
                    .sim
                    .living
                    .clans
                    .iter()
                    .find(|c| c.id == a.clan)
                    .is_some_and(|c| {
                        enlist::authority(c)
                            .siege_mandate(&db, &c.members)
                            .unwrap_or(false)
                    });
                a.review = now + 30_000;
            }
            if !valid {
                let mut old = self.armies.swap_remove(i);
                for m in &mut old.members {
                    release(&mut s.sim.living, m, now);
                }
                continue;
            }
            let c = s
                .sim
                .sieges
                .iter()
                .find(|c| c.id == a.castle)
                .expect("registered siege has a castle");
            let new_side = castle::siege_side(c, &s.npc_world.siege_runtime, a.clan)
                .expect("siege registration was checked");
            if new_side != a.side {
                a.side = new_side;
                a.march = Default::default();
                a.departed = false;
                a.watch = Default::default();
                a.garrison = Default::default();
                a.relief = Default::default();
                a.roads = Default::default();
                a.site_retry = 0;
                for m in &mut a.members {
                    m.action = fight::Action::Wait;
                    m.cast = None;
                    m.gathered = false;
                    m.journey = Default::default();
                    m.progress = 0;
                    m.seal_wait = None;
                    if m.deployed {
                        s.sim.living.bot_visibility.end_siege(m.id);
                        s.sim.living.bot_visibility.pve.remove(&m.id);
                    }
                }
            }
            if a.withdraw_if_lost(s, store, now) {
                let mut old = self.armies.swap_remove(i);
                for m in &mut old.members {
                    release(&mut s.sim.living, m, now);
                }
                continue;
            }
            i += 1;
        }
        if enabled {
            self.enroll(w, store, s, now);
            self.camps(w, s, now);
        }
        for a in &mut self.armies {
            a.supply(w, s, now);
            a.muster(s, now);
        }
    }

    fn enroll(&mut self, w: &LoadedWorldData, store: &Mutex<WorldStore>, s: &WorldState, now: i64) {
        let runtime = &s.npc_world.siege_runtime;
        for c in &s.sim.sieges {
            if now >= c.ends_at
                || c.starts_at.saturating_sub(now) > PREPARE
                || (!c.active && c.registrations.is_empty())
            {
                continue;
            }
            let Some(route) = campaign(c.id) else {
                continue;
            };
            let l = &s.sim.living;
            let candidates = c
                .registrations
                .iter()
                .map(|r| r.0)
                .chain(c.owner_clan_id)
                .chain(
                    runtime
                        .former_owners
                        .get(&c.id)
                        .into_iter()
                        .flatten()
                        .copied(),
                );
            for id in candidates {
                if self.armies.iter().any(|a| a.clan == id)
                    || self.retry.get(&(c.id, id)).is_some_and(|t| *t > now)
                    || s.sim
                        .sieges
                        .iter()
                        .any(|other| other.id != c.id && other.owner_clan_id == Some(id))
                {
                    continue;
                }
                let Some(side) = side(c, runtime, id, now) else {
                    continue;
                };
                let Some(clan) = l.clans.iter().find(|cl| cl.id == id) else {
                    continue;
                };
                if side == Side::Attacker && clan.level < rules::MIN_CLAN_LEVEL {
                    continue;
                }
                let Ok(db) = store.try_lock() else { return };
                let allowed = enlist::authority(clan)
                    .siege_mandate(&db, &clan.members)
                    .unwrap_or(false);
                drop(db);
                self.retry.insert((c.id, id), now + 30_000);
                if !allowed {
                    return;
                }
                let Some(roster) = Roster::read(w, l, clan) else {
                    return;
                };
                let plan = if side == Side::Attacker {
                    // A successful filing survives losses and new recruits. When
                    // the original formation no longer fits, keep the remaining
                    // members in supported groups instead of inventing troops.
                    let required = thresholds(w, &mut self.thresholds)[c.id as usize];
                    roster
                        .attack(route, required, c.ends_at - c.starts_at)
                        .unwrap_or_else(|| {
                            let mut p = roster.defense();
                            p.engineers = roster
                                .members
                                .iter()
                                .filter(|m| m.has_siege_skill)
                                .map(|m| m.character_id)
                                .take(2)
                                .collect();
                            p
                        })
                } else {
                    roster.defense()
                };
                self.retry.remove(&(c.id, id));
                self.armies.push(Army::new(route, clan, c, side, plan, now));
                // Spread display loading and initial path requests across ticks.
                return;
            }
        }
    }
}
