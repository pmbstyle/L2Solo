use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub boss: u32,
    pub npc: u32,
}

impl Target {
    pub(super) fn live(s: &WorldState, npc: u32) -> Option<Self> {
        let world = &s.npc_world;
        let root = world.minion_leader_by_npc.get(&npc).copied().unwrap_or(npc);
        let boss = world.npcs.get(&root)?;
        if !boss.template.raid_boss
            || boss.dead
            || !boss.template.is_attackable()
            || !boss.template.is_killable()
            || world.quest_spawns.contains_key(&root)
            || world.quest_spawns.contains_key(&npc)
        {
            return None;
        }
        let mob = world.npcs.get(&npc)?;
        (!mob.dead && mob.template.is_attackable() && mob.template.is_killable())
            .then_some(Self { boss: root, npc })
    }
    pub(super) fn player_action(s: &WorldState, c: &ConnSession) -> Option<Self> {
        [
            c.combat.active_cast.as_ref().map(|c| c.target_id),
            c.combat.pending_hit.map(|h| h.target_id),
            c.combat.auto_target_id,
            c.combat.repeat_target_id,
            c.player_approach.map(|a| a.target_id),
            c.skill_approach.map(|a| a.target_id),
        ]
        .into_iter()
        .flatten()
        .chain(c.combat.extra_hits.iter().map(|h| h.target_id))
        .find_map(|t| Self::live(s, t))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub pid: u64,
    pub target: Target,
    pub at: u64,
}
impl Hit {
    pub(super) fn valid(&self, s: &WorldState, now: u64) -> bool {
        js::check_recent_player_raid_hit(
            true,
            self.at as f64,
            self.target.npc as f64,
            self.target.boss as f64,
            now as f64,
        )
        .valid
            && Target::live(s, self.target.boss).is_some()
    }
}

pub(super) fn victim(s: &WorldState, npc: u32) -> Option<i64> {
    s.npc_world
        .npcs
        .get(&npc)?
        .combat
        .map(|c| i64::from(c.target_id))
}

#[derive(Default, Copy, Clone)]
pub(super) struct Contact {
    pub active: bool,
    pub victim: Option<i64>,
    pub main_engaged: bool,
}

impl Team {
    /// Only current combat counts. Reading the victim or a cast is cheaper
    /// than walking the contribution/hate tables, which can outlive a pull.
    pub(super) fn contact(&self, s: &WorldState, boss: u32) -> Contact {
        let mut c = Contact::default();
        for id in std::iter::once(boss).chain(raids::guard_ids(s, boss)) {
            if let Some(v) = victim(s, id)
                && let Some(m) = self.live(v)
            {
                if id == boss {
                    c.victim = Some(v);
                }
                c.main_engaged |= m.main;
                c.active = true;
            }
            if !c.active
                && self.members.iter().any(|m| {
                    m.alive
                        && !m.bot
                        && s.char_to_conn
                            .get(&m.id)
                            .and_then(|k| s.sessions.get(k))
                            .is_some_and(|ses| session_engages_npc(ses, id))
                })
            {
                c.active = true;
            }
        }
        c
    }
    pub(super) fn safe(&self, s: &WorldState, boss: u32) -> bool {
        std::iter::once(boss)
            .chain(raids::guard_ids(s, boss))
            .filter_map(|t| point(s, t))
            .all(|p| {
                self.members
                    .iter()
                    .filter(|m| m.alive)
                    .all(|m| distance(m.pos, p) >= js::RAID_RETREAT_SAFE_DISTANCE)
            })
    }
}
