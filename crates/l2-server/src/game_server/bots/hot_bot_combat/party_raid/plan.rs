use super::*;
use l2_bot_ai_core::combat_policy::party_heal_raid_priority;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::game_server::bots::hot_bot_combat) enum Goal {
    Wait,
    Recover,
    Approach(Point, f64),
    Escape(Point),
    Attack(u32),
}
impl Goal {
    pub(super) fn walking(self) -> bool {
        matches!(self, Self::Approach(..) | Self::Escape(_))
    }
}
#[derive(Clone, Copy, Debug)]
pub(in crate::game_server::bots::hot_bot_combat) struct Order {
    pub boss: u32,
    pub main: u64,
    pub preparing: bool,
    pub tank: Option<i64>,
    pub goal: Goal,
    pub aid: bool,
    pub taunt: bool,
    pub combat: bool,
    pub rebuff: bool,
}
impl Order {
    pub fn target(self) -> Option<u32> {
        match self.goal {
            Goal::Attack(id) => Some(id),
            _ => None,
        }
    }
    pub fn recovering(self) -> bool {
        self.goal == Goal::Recover
    }
}

fn bot(s: &WorldState, id: i64) -> Option<&BotState> {
    let l = &s.sim.living;
    l.by_id.get(&id).map(|&i| &l.bots[i])
}

impl Team {
    fn focus(&mut self, w: &LoadedWorldData, s: &WorldState, f: &Fight) -> Option<u32> {
        self.adds.clear();
        for id in raids::guard_ids(s, f.boss) {
            if Target::live(s, id).is_none() {
                continue;
            }
            let t = s.npc_world.npcs[&id].template.self_id;
            let heals = w.npc_combat_skills.get(&t).is_some_and(|v| {
                v.iter()
                    .any(|a| a.category == l2_world_data::SKILL_CAT_HEAL)
            });
            self.adds.push(js::ClanRaidMinionIn {
                id: id as f64,
                heals,
                sleeping: raids::controlled(s, id),
            });
        }
        if self.adds.is_empty() {
            return None;
        }
        let boss = Some(f.boss as f64);
        js::plan_clan_raid_combat(boss, boss, f.focus.map(f64::from), &self.adds)
            .focus_index
            .filter(|&idx| !self.adds[idx].sleeping)
            .map(|i| self.adds[i].id as u32)
    }

    /// Assign one rescuer to an engaged add. Holders on cooldown still
    /// count as holders, so off-tanks never pull adds away from each other.
    fn pickup(&self, s: &WorldState, f: &Fight, now: u64) -> Option<(i64, u32)> {
        let holder = |id| {
            f.tank == Some(id)
                || bot(s, id).is_some_and(|b| {
                    b.profile
                        .as_ref()
                        .is_some_and(|p| p.tactics.aggression.is_some())
                })
        };
        self.adds
            .iter()
            .filter(|a| !a.sleeping)
            .filter_map(|a| {
                let id = a.id as u32;
                let victim = self.live(activity::victim(s, id)?)?;
                if holder(victim.id) || f.taunts.get(&id).is_some_and(|&t| t > now) {
                    return None;
                }
                let role = bot(s, victim.id)
                    .map(|b| b.role.as_str())
                    .unwrap_or_default();
                let priority = match role {
                    "healer" | "buffer" => 0,
                    "archer" | "mage" => 1,
                    _ => 2,
                };
                let loc = point(s, id)?;
                let provider = self
                    .members
                    .iter()
                    .filter(|m| {
                        m.alive
                            && m.bot
                            && !m.healer
                            && m.pid == victim.pid
                            && f.tank != Some(m.id)
                            && m.eligible(s, f.boss)
                            && m.rules.assists()
                            && orders_allow(s, m.id, id)
                    })
                    .filter_map(|m| {
                        let b = bot(s, m.id)?;
                        let action = b.profile.as_ref()?.tactics.aggression.as_deref()?;
                        let d = distance(m.pos, loc);
                        if d > 1800.
                            || !b.buffs.available(action.skill.skill_id, now)
                            || b.mp < action.skill.mp_cost + b.max_mp * 0.08
                            || b.hp <= action.hp
                            || s.sim
                                .living
                                .bot_visibility
                                .pve
                                .get(&m.id)
                                .is_some_and(|p| p.pending_skill.is_some())
                        {
                            return None;
                        }
                        Some((d as u32, m.id))
                    })
                    .min()?;
                Some(((priority, f.focus != Some(id), id), provider.1, id))
            })
            .min()
            .map(|(_, m, id)| (m, id))
    }

    fn healer(&self, s: &WorldState, m: &Member, f: &Fight, incoming: bool, now: u64) -> Goal {
        let Some(b) = bot(s, m.id) else {
            return Goal::Wait;
        };
        let Some(p) = &b.profile else {
            return Goal::Wait;
        };
        let peers = || self.members.iter().filter(|v| v.pid == m.pid && v.alive);
        let patient = peers()
            .filter(|v| distance(v.pos, m.pos) <= 1800.)
            .filter_map(|v| {
                let priority =
                    party_heal_raid_priority(v.hp / v.max_hp.max(1.), Some(v.id) == f.tank);
                priority.is_finite().then_some((
                    priority as u32,
                    (v.hp / v.max_hp.max(1.) * 10000.) as u32,
                    v.id,
                ))
            })
            .min()
            .and_then(|(_, _, id)| self.live(id));
        if incoming {
            return Goal::Wait;
        }
        if let Some(ally) = patient {
            if ally.id != m.id
                && let Some(reach) = p
                    .tactics
                    .restores
                    .iter()
                    .filter(|a| {
                        !a.mana
                            && !a.self_only
                            && a.cost <= b.mp
                            && a.hp_cost < b.hp
                            && b.buffs.available(a.id, now)
                            && s.sim
                                .living
                                .bot_visibility
                                .orders
                                .preference(m.id, ally.id, a.id)
                                != Some(false)
                    })
                    .map(|a| {
                        if a.range > 0. {
                            a.range
                        } else if a.group {
                            1000.
                        } else {
                            600.
                        }
                    })
                    .max_by(f64::total_cmp)
            {
                return Goal::Approach(ally.pos, (reach - 32.).max(20.));
            }
            if b.mp >= b.max_mp * 0.2 {
                return Goal::Wait;
            }
        }
        let anchor = f
            .tank
            .and_then(|id| self.live(id))
            .filter(|v| v.pid == m.pid)
            .or_else(|| peers().find(|v| v.id != m.id));
        if let Some(anchor) = anchor
            && distance(anchor.pos, m.pos) > 700.
        {
            return Goal::Approach(anchor.pos, 600.);
        }
        let seated = s
            .sim
            .living
            .bot_visibility
            .pve
            .get(&m.id)
            .is_some_and(|v| v.resting);
        if b.mp < b.max_mp * if seated { 0.98 } else { 0.9 }
            && peers().all(|v| distance(m.pos, v.pos) <= 900.)
        {
            Goal::Recover
        } else {
            Goal::Wait
        }
    }
}

impl Fight {
    fn ready(&self, team: &Team, s: &WorldState) -> bool {
        let Some(t) = self.tank.and_then(|id| team.live(id)) else {
            return false;
        };
        t.bot
            && t.tank
            && t.main
            && t.eligible(s, self.boss)
            && js::is_raid_opener_ready(t.hp, t.max_hp)
            && team
                .members
                .iter()
                .filter(|m| m.main)
                .all(|m| m.alive && !m.far(self.origin))
            && t.rules.engages(t.id, None, false, true)
    }
    pub(super) fn issue(
        &mut self,
        w: &LoadedWorldData,
        s: &WorldState,
        team: &mut Team,
        contact: activity::Contact,
        commands: &mut HashMap<i64, Order>,
        now: u64,
    ) {
        self.taunts.retain(|_, expires| *expires > now);
        self.focus = team.focus(w, s, self);
        let ready = self.phase == Phase::Opening && self.ready(team, s);
        let pickup = (self.phase == Phase::Combat)
            .then(|| team.pickup(s, self, now))
            .flatten();
        for m in team.members.iter().filter(|m| m.bot) {
            if !m.alive {
                self.recovering.insert(m.id);
                continue;
            }
            if m.hp >= m.max_hp * 0.65 {
                self.recovering.remove(&m.id);
            }
            let is_tank = self.tank == Some(m.id);
            let incoming = contact.victim == Some(m.id)
                || team
                    .adds
                    .iter()
                    .any(|a| activity::victim(s, a.id as u32) == Some(m.id));
            let pending = s
                .sim
                .living
                .bot_visibility
                .pve
                .get(&m.id)
                .and_then(|p| p.pending_skill?.taunt_target())
                .filter(|&id| {
                    id == self.boss && is_tank
                        || team.adds.iter().any(|a| a.id == id as f64 && !a.sleeping)
                });
            let mut order = Order {
                main: team.main,
                preparing: !m.main && self.phase == Phase::Opening,
                boss: self.boss,
                tank: self.tank,
                goal: Goal::Wait,
                aid: m.eligible(s, self.boss) && self.phase != Phase::Retreat,
                taunt: false,
                combat: self.phase == Phase::Combat,
                rebuff: self.recovering.contains(&m.id),
            };
            order.goal = if self.phase == Phase::Retreat {
                let nearest = std::iter::once(self.boss)
                    .chain(team.adds.iter().map(|a| a.id as u32))
                    .filter_map(|id| point(s, id))
                    .min_by_key(|&p| distance(m.pos, p) as u64);
                nearest
                    .filter(|&p| distance(m.pos, p) < 2200.)
                    .map_or(Goal::Wait, Goal::Escape)
            } else if !order.aid || self.tank.is_none() {
                Goal::Wait
            } else if self.recovering.contains(&m.id) {
                if incoming { Goal::Wait } else { Goal::Recover }
            } else if m.main && self.phase == Phase::Opening && m.far(self.origin) {
                Goal::Approach(self.origin, 420.)
            } else if order.preparing
                && !incoming
                && bot(s, m.id).is_some_and(|b| {
                    !l2_bot_ai_core::combat_policy::rest_raid_ready(
                        b.hp,
                        b.max_hp,
                        b.mp,
                        b.max_mp,
                        0.,
                        0.,
                        b.profile.as_ref().is_some_and(|p| p.tactics.rest_mana),
                    )
                })
            {
                Goal::Recover
            } else if m.healer {
                team.healer(s, m, self, incoming, now)
            } else if self.phase == Phase::Opening && (!ready || !is_tank) {
                if is_tank && !incoming && !js::is_raid_opener_ready(m.hp, m.max_hp) {
                    Goal::Recover
                } else {
                    Goal::Wait
                }
            } else if !m.main && !self.auxiliary_ready {
                Goal::Wait
            } else if let Some(target) = pending {
                // Reuse is reserved at cast start. A paid taunt owns the
                // slot until release, even when the focus add changes.
                order.taunt = true;
                Goal::Attack(target)
            } else if let Some((_, target)) = pickup.filter(|(id, _)| *id == m.id) {
                order.taunt = true;
                Goal::Attack(target)
            } else if !is_tank && (!self.opened || contact.victim == Some(m.id)) {
                Goal::Wait
            } else {
                let target = if is_tank {
                    self.boss
                } else {
                    self.focus.unwrap_or(self.boss)
                };
                let entitled = js::can_engage_player_raid(
                    !m.main,
                    true,
                    true,
                    self.phase.name(),
                    Some(m.id as f64),
                    self.tank.map(|t| t as f64),
                    None,
                    Some(target as f64),
                    Some(self.boss as f64),
                );
                let victim = activity::victim(s, target).filter(|&id| team.live(id).is_some());
                if entitled
                    && m.rules
                        .engages(m.id, victim, self.phase == Phase::Combat, ready)
                {
                    order.taunt = is_tank
                        && contact.victim != Some(m.id)
                        && !self.taunts.contains_key(&target);
                    Goal::Attack(target)
                } else {
                    Goal::Wait
                }
            };
            if order.target().is_some_and(|t| !orders_allow(s, m.id, t)) {
                order.goal = Goal::Wait;
                order.taunt = false;
            }
            commands.insert(m.id, order);
        }
    }
}
