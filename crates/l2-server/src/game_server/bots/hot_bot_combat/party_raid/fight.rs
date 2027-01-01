use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Opening,
    Combat,
    Retreat,
    Disengaged,
}

impl Phase {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Opening => "opening",
            Self::Combat => "combat",
            Self::Retreat => "retreat",
            Self::Disengaged => "disengaged",
        }
    }
}

pub(super) struct Fight {
    pub leader: i64,
    pub started: u64,
    pub boss: u32,
    pub tank: Option<i64>,
    pub origin: Point,
    pub phase: Phase,
    pub focus: Option<u32>,
    pub opened: bool,
    pub auxiliary_ready: bool,
    pub recovering: HashSet<i64>,
    pub taunts: HashMap<u32, u64>,
    opener: Option<i64>,
    since: Option<u64>,
    active: u64,
}

fn mode(pull: Pull) -> &'static str {
    match pull {
        Pull::Off => "off",
        Pull::Leader => "leader",
        Pull::Member(_) => "member",
        Pull::Auto => "auto",
    }
}

impl Fight {
    fn new(
        w: &LoadedWorldData,
        s: &WorldState,
        team: &mut Team,
        leader: i64,
        boss: u32,
        now: u64,
    ) -> Option<Self> {
        let origin = point(s, leader as u32)?;
        let opener = team.pick(w, s, boss);
        let tank = team
            .live(leader)
            .filter(|m| m.tank)
            .map(|m| m.id)
            .or(opener);
        Some(Self {
            leader,
            started: now,
            boss,
            opener,
            tank,
            phase: Phase::Opening,
            origin,
            active: now,
            since: None,
            opened: false,
            auxiliary_ready: false,
            focus: None,
            recovering: HashSet::new(),
            taunts: HashMap::new(),
        })
    }

    fn can_pull(
        s: &mut WorldState,
        team: &Team,
        leader: i64,
        boss: u32,
        blocked: Option<u32>,
    ) -> bool {
        let Some(me) = team.live(leader) else {
            return false;
        };
        let Some(dst) = point(s, boss) else {
            return false;
        };
        let origin = me.pos;
        let other = team
            .members
            .iter()
            .filter(|m| m.main && m.bot && m.alive)
            .filter_map(|m| s.sim.living.bot_visibility.pve.get(&m.id)?.target_npc_id)
            .any(|n| {
                s.npc_world.npcs.get(&n).is_some_and(|t| !t.dead) && Target::live(s, n).is_none()
            });
        js::can_start_player_raid_pull_geometry(
            mode(team.pull()),
            blocked.map(f64::from),
            Some(boss as f64),
            other,
            "field",
            origin.0.into(),
            origin.1.into(),
            origin.2.into(),
            dst.0.into(),
            dst.1.into(),
            dst.2.into(),
        ) && !mob_has_human_player_engagement(s, boss, leader as u32)
            && s.geodata.has_line_of_sight(origin, dst)
    }

    fn expired(&self, s: &WorldState, team: &Team, now: u64) -> bool {
        let Some(a) = point(s, self.leader as u32) else {
            return true;
        };
        let Some(b) = point(s, self.boss) else {
            return true;
        };
        js::should_clear_disengaged_raid(
            now as f64,
            self.active as f64,
            mode(team.pull()),
            true,
            true,
            a.0.into(),
            a.1.into(),
            a.2.into(),
            b.0.into(),
            b.1.into(),
            b.2.into(),
        )
    }

    fn step(
        &mut self,
        w: &LoadedWorldData,
        s: &WorldState,
        team: &mut Team,
        selected: Option<u32>,
        hit: Option<Hit>,
        contact: activity::Contact,
        now: u64,
    ) -> bool {
        if self.phase == Phase::Retreat {
            return true;
        }
        let recent = hit.filter(|h| h.target.boss == self.boss);
        let active = contact.active || recent.is_some();
        let mut input = js::RaidPhaseStepIn {
            phase: self.phase.name().to_owned(),
            raid_boss_id: self.boss as f64,
            opener_id: self.opener.map(|id| id as f64),
            main_tank_id: self.tank.map(|id| id as f64),
            last_active_at: self.active as f64,
            tank_opening_since: self.since.map(|t| t as f64),
            raid_opened_boss_id: self.opened.then_some(self.boss as f64),
            now: now as f64,
            selected_matches: selected == Some(self.boss),
            pull_mode: mode(team.pull()).to_owned(),
            active_combat: active,
            active_at: if contact.active {
                Some(now as f64)
            } else {
                recent.map(|h| h.at as f64)
            },
            boss_victim_id: contact.victim.map(|id| id as f64),
            last_hit_is_boss: recent.is_some_and(|h| h.target.npc == self.boss),
            last_hit_at: recent.map(|h| h.at as f64),
            opener_still_available: self
                .opener
                .and_then(|id| team.live(id))
                .is_some_and(|m| m.bot && m.main && m.eligible(s, self.boss)),
            leader_is_tank: team.live(self.leader).is_some_and(|m| m.tank),
            leader_id: Some(self.leader as f64),
        };
        let pre = js::step_raid_phase_pre_tank(&input);
        if pre.action == "cancel_opening" {
            return false;
        }
        if pre.need_replace_opener {
            let new = team.pick(w, s, self.boss);
            if self.tank == self.opener {
                self.tank = new
            }
            self.opener = new;
        } else {
            self.tank = pre.main_tank_id.map(|n| n as i64);
        }
        if pre.need_sync_tank {
            let sync = team.sync_tank(s, self.boss, self.tank, contact.victim);
            if sync.set_retreat {
                self.phase = Phase::Retreat;
                return true;
            }
            if let Some(id) = sync.new_main_tank_id {
                self.tank = Some(id as i64);
            }
        }
        input.main_tank_id = self.tank.map(|id| id as f64);
        input.opener_id = self.opener.map(|id| id as f64);
        let post = js::step_raid_phase_post_tank(&input);
        if post.action == "disengage" {
            self.phase = Phase::Disengaged;
            self.auxiliary_ready = false;
            return true;
        }
        if post.phase == "combat" {
            self.phase = Phase::Combat;
            self.auxiliary_ready |= contact.main_engaged
                || recent.is_some()
                || main_opened_raid(s, self.leader, self.boss);
        }
        self.active = post.last_active_at as u64;
        self.since = post.tank_opening_since.map(|v| v as u64);
        self.opened = post.raid_opened_boss_id == Some(self.boss as f64);
        true
    }
}

impl Board {
    pub(super) fn sync(
        &mut self,
        w: &LoadedWorldData,
        s: &mut WorldState,
        pid: u64,
        leader: i64,
        now: u64,
    ) {
        let mut fight = self
            .fights
            .remove(&pid)
            .filter(|f| Target::live(s, f.boss).is_some());
        let Some(c) = s.sessions.get(&s.char_to_conn[&leader]) else {
            return;
        };
        let Some(me) = s.hot_world.get_entity(leader as u32) else {
            return;
        };
        let alive = me.flags & FLAG_ALIVE != 0 && me.hp > 0.;
        let selected = c
            .target_id
            .filter(|_| alive)
            .and_then(|n| Target::live(s, n as u32))
            .map(|t| t.boss);
        let blocked = self.blocked.get(&pid).map(|v| v.1);
        if selected != blocked {
            self.blocked.remove(&pid);
        }
        let hit = self.recent.get(&leader).copied().filter(|_| alive);
        let confirmed = if alive {
            Target::player_action(s, c)
                .map(|t| t.boss)
                .or_else(|| hit.map(|h| h.target.boss))
        } else {
            None
        };
        if fight.is_none() && selected.is_none() && confirmed.is_none() {
            return;
        }
        let team = &mut self.scratch;
        if !team.load(s, pid, leader) {
            return;
        }
        if let Some(f) = fight.as_mut().filter(|f| f.phase == Phase::Disengaged) {
            if f.expired(s, team, now) {
                fight = None;
            } else if team.contact(s, f.boss).active {
                f.phase = Phase::Combat;
            } else if selected.is_some_and(|id| id != f.boss)
                || confirmed.is_some_and(|id| id != f.boss)
            {
                fight = None;
            } else {
                self.fights.insert(pid, fight.expect("disengaged fight is still active"));
                return;
            }
        }
        let current = fight.as_ref().map(|f| f.boss);
        let switching = selected.filter(|id| Some(*id) != current);
        let may_switch = fight.as_ref().is_none_or(|f| f.phase == Phase::Opening);
        let start = switching
            .filter(|&id| team.contact(s, id).active)
            .or_else(|| {
                confirmed.filter(|&id| may_switch && Some(id) != current && Some(id) != blocked)
            })
            .or_else(|| {
                switching.filter(|&id| may_switch && Fight::can_pull(s, team, leader, id, blocked))
            });
        if let Some(id) = start {
            fight = Fight::new(w, s, team, leader, id, now);
        }
        let Some(mut f) = fight else { return };
        let contact = team.contact(s, f.boss);
        if !f.step(w, s, team, selected, hit, contact, now) {
            return;
        }
        let lost = f.phase == Phase::Retreat && !contact.active && team.safe(s, f.boss);
        let unreachable = f.phase == Phase::Opening
            && f.tank
                .and_then(|id| s.sim.living.bot_visibility.pve.get(&id))
                .is_some_and(|p| p.is_blacklisted(f.boss, now));
        if lost || unreachable {
            self.blocked.insert(pid, (leader, f.boss));
            self.recent.remove(&leader);
            return;
        }
        if f.phase != Phase::Disengaged {
            f.issue(w, s, team, contact, &mut self.commands, now);
        }
        self.fights.insert(pid, f);
    }
}
