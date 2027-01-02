use super::*;

pub(super) struct Member {
    pub id: i64,
    pub pid: u64,
    pub main: bool,
    pub leader: bool,
    pub bot: bool,
    pub tank: bool,
    pub healer: bool,
    pub pos: Point,
    pub alive: bool,
    pub level: i32,
    pub hp: f64,
    pub max_hp: f64,
    pub rules: Rules,
}

impl Member {
    pub(super) fn eligible(&self, s: &WorldState, boss: u32) -> bool {
        let t = &s.npc_world.npcs[&boss].template;
        l2_world_data::spawn::grand_boss_respawn_hours(t.self_id).is_some()
            || !l2_c4_rules_core::raid_curse_applies(self.level, t.level)
    }
    pub(super) fn far(&self, origin: Point) -> bool {
        f64::from(self.pos.0.abs_diff(origin.0)).hypot(f64::from(self.pos.1.abs_diff(origin.1)))
            > js::RAID_PULL_RADIUS
    }
}

#[derive(Default)]
pub(super) struct Team {
    pub main: u64,
    pub members: Vec<Member>,
    candidates: Vec<js::OpenerCandidate>,
    pub tanks: Vec<js::RaidTankSyncMemberIn>,
    pub adds: Vec<js::ClanRaidMinionIn>,
}
impl Team {
    pub(super) fn live(&self, id: i64) -> Option<&Member> {
        self.members.iter().find(|m| m.id == id && m.alive)
    }
    pub(super) fn pull(&self) -> Pull {
        self.members
            .iter()
            .find(|m| m.bot && m.main)
            .map_or(Pull::Off, |m| m.rules.pull)
    }
    pub(super) fn load(&mut self, s: &WorldState, main: u64, leader: i64) -> bool {
        self.main = main;
        self.members.clear();
        let l = &s.sim.living;
        for (pid, ids) in s.sim.parties.command_rosters(main) {
            for &id in ids {
                let b = l.by_id.get(&id).map(|&idx| &l.bots[idx]);
                let bot = b.is_some();
                let (level, tank, healer) = if let Some(b) = b {
                    if b.activity != "party_companion" || b.dispatched() {
                        continue;
                    }
                    (b.level, b.role == "tank", b.role == "healer")
                } else {
                    let Some(session) = s.char_to_conn.get(&id).and_then(|k| s.sessions.get(k))
                    else {
                        continue;
                    };
                    let actor = session.actor.as_ref();
                    let tank = actor.is_some_and(|a| {
                        infer_role(&ActorRoleInput {
                            class_id: Some(i64::from(a.class_id)),
                            level: None,
                            bot_character_id: None,
                        }) == "tank"
                    });
                    (actor.map_or(1, |a| a.level), tank, false)
                };
                // A distant member still prevents an automatic pull. Never
                // instantiate a hot actor or send a bot across the world here.
                let snap = s.hot_world.get_entity(id as u32);
                let Some(pos) = snap
                    .as_ref()
                    .map(support::point)
                    .or_else(|| b.map(|b| (b.loc_x, b.loc_y, b.loc_z)))
                else {
                    continue;
                };
                let (hp, max_hp, alive) = snap
                    .map(|t| {
                        (
                            t.hp as f64,
                            t.max_hp as f64,
                            t.flags & FLAG_ALIVE != 0 && t.hp > 0.,
                        )
                    })
                    .unwrap_or_else(|| {
                        b.map_or((0., 1., false), |b| (b.hp, b.max_hp, !b.dead && b.hp > 0.))
                    });
                self.members.push(Member {
                    id,
                    pid,
                    main: pid == main,
                    leader: id == leader,
                    bot,
                    tank,
                    healer,
                    pos,
                    alive: alive && !b.is_some_and(|b| b.dead),
                    level,
                    hp,
                    max_hp,
                    rules: l.bot_visibility.orders.rules(id),
                });
            }
        }
        self.members.iter().any(|m| m.bot) && self.members.iter().any(|m| m.leader)
    }

    pub(super) fn pick(&mut self, w: &LoadedWorldData, s: &WorldState, boss: u32) -> Option<i64> {
        let pull = self.pull();
        self.candidates.clear();
        let l = &s.sim.living;
        for m in self
            .members
            .iter()
            .filter(|m| m.bot && m.main && m.alive && m.eligible(s, boss))
        {
            let b = &l.bots[l.by_id[&m.id]];
            let profile = b.profile.as_ref();
            self.candidates.push(js::OpenerCandidate {
                id: m.id as f64,
                is_tank: m.tank,
                has_heavy_armor: profile.is_some_and(|p| {
                    p.kit.items.iter().any(|i| {
                        i.equipped
                            && w.static_world
                                .get_item_meta(i.self_id)
                                .is_some_and(|t| t.kind == "Armor.Chain")
                    })
                }),
                hp: m.hp,
                max_hp: m.max_hp,
                p_def: profile.map_or(0., |p| p.stats.p_def),
            });
        }
        if let Pull::Member(id) = pull
            && self
                .candidates
                .iter()
                .any(|c| c.id == id as f64 && c.is_tank)
        {
            return Some(id);
        }
        js::select_raid_opener(&self.candidates).map(|i| self.candidates[i].id as i64)
    }

    pub(super) fn sync_tank(
        &mut self,
        s: &WorldState,
        boss: u32,
        tank: Option<i64>,
        victim: Option<i64>,
    ) -> js::RaidTankSyncOut {
        self.tanks.clear();
        self.tanks
            .extend(self.members.iter().filter(|m| m.alive && m.main).map(|m| {
                js::RaidTankSyncMemberIn {
                    id: m.id as f64,
                    is_leader: m.leader,
                    is_tank: m.tank,
                    above_raid_threshold: !m.eligible(s, boss),
                }
            }));
        js::sync_raid_tank(
            tank.unwrap_or_default() as f64,
            victim.unwrap_or_default() as f64,
            &self.tanks,
        )
    }
}
