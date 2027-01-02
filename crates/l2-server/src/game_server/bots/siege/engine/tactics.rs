//! One crew per assault. A live machine wins over an in-flight cast,
//! which wins over the next engineer with enough MP and crystals.
use super::*;
use assembly::Army;
use fight::{Action, Order};
use l2_siege_core::attack_plan::{ApproachCandidate, select_approach};

#[derive(Default)]
pub(in crate::game_server::bots::siege) struct Crew {
    pub controller: Option<i64>,
    pub melee: usize,
    equipped: bool,
    live: bool,
    casting: bool,
}

#[derive(Default)]
pub(in crate::game_server::bots::siege) struct Breach {
    door: u32,
    hp: i64,
    changed: i64,
    first_cast: bool,
    pub withdraw: bool,
}

impl Crew {
    pub fn scan(w: &LoadedWorldData, s: &WorldState, a: &Army, now: i64) -> Self {
        let mut crew = Self::default();
        let mut ready = None;
        let mut casting = None;
        let flag = castle::has_alive_hq_for_clan(s, a.castle, a.clan);
        for m in &a.members {
            let Some(b) = s
                .sim
                .living
                .by_id
                .get(&m.id)
                .and_then(|&i| s.sim.living.bots.get(i))
            else {
                continue;
            };
            if b.dead
                || b.hp <= 0.
                || !m.deployed
                || b.clan_id != a.clan
                || s.char_to_conn.contains_key(&m.id)
            {
                continue;
            }
            if (!m.reserve || !flag) && goals::hand(b) {
                crew.melee += 1;
            }
            if !m.engineer {
                continue;
            }
            if let Some(id) = s.npc_world.active_summon_for_owner(m.id) {
                if s.npc_world
                    .summons
                    .get(&id)
                    .and_then(|pet| pet.weapon.as_ref())
                    .is_some_and(|v| v.bot())
                {
                    crew.controller.get_or_insert(m.id);
                    crew.live = true;
                }
            } else if m.cast.is_some_and(|c| weapons::is_engine(c.skill)) {
                casting.get_or_insert(m.id);
                crew.casting = true;
            } else if available(w, s, b, None).is_some() {
                crew.equipped = true;
                if ready.is_none() && available(w, s, b, Some(now as u64)).is_some() {
                    ready = Some(m.id);
                }
            }
        }
        crew.controller = crew.controller.or(casting).or(ready);
        crew
    }

    pub fn can_deploy(&self) -> bool {
        self.live || self.casting || self.equipped
    }

    pub fn order(
        &self,
        id: i64,
        here: Point,
        d: &castle::CastleDoorState,
        post: Station,
        pad: Option<Point>,
        outer: bool,
        engine: bool,
    ) -> Option<Order> {
        if self.controller != Some(id)
            || (!engine && !self.live && (outer || d.hp <= self.melee as i64 * 95 * 300))
        {
            return None;
        }
        let at = pad.unwrap_or(post.strike);
        Some(
            if distance(here, at) > if pad.is_some() { 24. } else { 100. } {
                Order::Move(at)
            } else {
                Order::Act(Action::Engine(d.object_id, post))
            },
        )
    }

    /// Price both a hand attack and a machine at the same main gate.
    /// The selected index identifies the approach, not the kind of attack.
    fn approach(&self, s: &mut WorldState, a: &Army, allow_engine: bool) -> Option<(usize, bool)> {
        let mut list = Vec::with_capacity(a.route.approaches.len() + 1);
        for (i, g) in a.route.approaches.iter().enumerate() {
            let Some(gate) = goals::door(s, g.door) else {
                continue;
            };
            if gate.open || gate.is_destroyed() {
                return Some((i, false));
            }
            if gate.invulnerable {
                continue;
            }
            let door_hp = gate.hp as f64;
            let p = goals::pos(g.outside);
            let defenders = s
                .npc_world
                .siege_runtime
                .guards
                .iter()
                .filter(|v| {
                    v.castle_id == a.castle
                        && !v.dead
                        && (v.x - g.outside.loc_x).hypot(v.y - g.outside.loc_y) < 900.
                        && s.geodata
                            .has_line_of_sight((v.x as i32, v.y as i32, v.z as i32), p)
                })
                .count();
            list.push(ApproachCandidate {
                index: i,
                is_golem: g.golem,
                outside: g.outside,
                defenders,
                door_hp,
            });
        }
        let extra = a.route.approaches.len();
        if let Some(gate) = list.first().filter(|g| g.index == 0 && !g.is_golem) {
            list.push(ApproachCandidate {
                index: extra,
                is_golem: true,
                outside: gate.outside,
                defenders: gate.defenders,
                door_hp: gate.door_hp,
            });
        }
        let key = select_approach(
            &list,
            allow_engine && self.can_deploy(),
            self.melee,
            a.route.camp,
        )?;
        if key == extra {
            Some((0, true))
        } else {
            Some((key, a.route.approaches[key].golem))
        }
    }

    pub fn review(&self, s: &mut WorldState, a: &mut Army, now: i64) {
        if a.march.legs.is_empty() {
            let Some((front, engine)) = self.approach(s, a, true) else {
                return;
            };
            a.march = goals::Route::build(a.route, front, engine);
        }
        if !a.march.machine || !a.departed || castle::targets::rival(s, a.castle, a.clan) {
            a.breach = Default::default();
            return;
        }
        let key = a.route.approaches[a.march.front].door;
        let Some(d) = goals::door(s, key) else { return };
        if d.open || d.is_destroyed() {
            a.breach = Default::default();
            return;
        }
        let b = &mut a.breach;
        if b.door != key || d.hp < b.hp || self.casting && !b.first_cast {
            b.door = key;
            b.changed = now;
            b.first_cast |= self.casting;
        }
        b.hp = d.hp;
        if self.casting || now.saturating_sub(b.changed) < 480_000 {
            return;
        }
        if let Some((i, _)) = self.approach(s, a, false) {
            a.breach = Default::default();
            a.march = goals::Route::build(a.route, i, false);
            for m in &mut a.members {
                m.progress = 0;
                if let Some(id) = s.npc_world.active_summon_for_owner(m.id)
                    && let Some(arm) = s
                        .npc_world
                        .summons
                        .get_mut(&id)
                        .and_then(|v| v.weapon.as_mut())
                    && arm.bot()
                {
                    // The native summon loop broadcasts removal on its next tick.
                    arm.assign(0);
                }
            }
        } else {
            a.breach.withdraw = true;
        }
    }
}
