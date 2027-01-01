//! One strategic pass per second. Ordinary bot combat owns strikes and
//! recovery between these decisions. A route never implies a successful hit.
use super::super::living_world::stop_bot_movement;
use super::*;
use assembly::{Army, Member};
use castle::SiegeFaction;
use goals::{Leg, pos};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Action {
    #[default]
    Wait,
    Npc(u32),
    Rival(i64),
    Door(u32),
    Flag,
    Seal(u32),
    Engine(u32, engine::Station),
}

impl Action {
    pub fn npc(self) -> Option<u32> {
        if let Self::Npc(id) = self {
            Some(id)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Order {
    Move(Point),
    Act(Action),
}

pub(super) fn location(b: &BotState) -> Point {
    (b.loc_x, b.loc_y, b.loc_z)
}
pub(super) fn distance(a: Point, b: Point) -> f64 {
    (f64::from(a.0) - f64::from(b.0))
        .hypot(f64::from(a.1) - f64::from(b.1))
        .hypot(f64::from(a.2) - f64::from(b.2))
}

pub(super) fn formation(p: Point, id: i64, scale: i32) -> Point {
    const RING: [(i32, i32); 9] = [
        (0, 0),
        (1, 0),
        (0, -1),
        (-1, 0),
        (0, 1),
        (-1, 1),
        (1, -1),
        (-1, -1),
        (1, 1),
    ];
    let (x, y) = RING[id.rem_euclid(9) as usize];
    (p.0 + x * scale, p.1 + y * scale, p.2)
}

pub(super) fn order(s: &mut WorldState, idx: usize, m: &mut Member, want: Order, now: i64) {
    let l = &mut s.sim.living;
    let b = &mut l.bots[idx];
    if m.cast.is_some() {
        return;
    }
    let enemy = if let Order::Act(Action::Rival(id)) = want {
        Some(id)
    } else {
        None
    };
    l.bot_visibility.skirmish(m.id, enemy, now);
    match want {
        Order::Move(p) => {
            m.action = Action::Wait;
            let goal = b
                .route
                .last()
                .copied()
                .unwrap_or((b.target_x, b.target_y, b.target_z));
            // A* accepts a stand point within its goal tolerance. Preserve
            // that route through the corners instead of resetting it every
            // strategic tick when the final point was snapped to a floor.
            let on_route =
                (!b.route.is_empty() || b.move_ends_ms > now) && distance(goal, p) <= 56.;
            if goal != p && !on_route {
                stop_bot_movement(b, now);
                (b.target_x, b.target_y, b.target_z) = p;
            }
        }
        Order::Act(action) => {
            if !matches!(action, Action::Npc(_)) {
                stop_bot_movement(b, now);
            }
            m.action = action;
        }
    }
}

pub(super) fn in_post(p: Point, bounds: [f64; 6]) -> bool {
    rules::contains_area_slice(
        l2_siege_core::profiles_data::Point3 {
            loc_x: p.0 as f64,
            loc_y: p.1 as f64,
            loc_z: p.2 as f64,
        },
        bounds,
        &[],
    )
}

mod hall;

struct Battle<'a> {
    castle: u32,
    clan: i64,
    lead: i64,
    command: usize,
    escort: hall::Escort,
    teleport_room: Option<[f64; 6]>,
    route: &'static Campaign,
    roads: &'a mut travel::Roads,
    urgent: bool,
    legs: &'a [Leg],
    crew: engine::Crew,
    outer_open: bool,
    camp: Point,
    screen: &'a mut screen::Screen,
    field: &'a mut opposition::Field,
    sweep: Option<Point>,
    flag: bool,
    rival: Option<rivals::Flag>,
    relief: relief::Relief,
    start: bool,
    deployed: bool,
}

impl Battle<'_> {
    fn next(&mut self, s: &mut WorldState, idx: usize, m: &mut Member, now: i64) -> Order {
        let b = &s.sim.living.bots[idx];
        let here = location(b);
        let leader = m.id == self.lead;
        let at_camp = distance(here, self.camp);
        if !m.gathered {
            if at_camp > 220. {
                if self.screen.pursued(m.id) {
                    m.journey.interrupt();
                    if let Some(guard) = self.screen.choose(s, idx, m, None, now) {
                        return Order::Act(Action::Npc(guard));
                    }
                    return Order::Move(formation(self.camp, m.id, 62));
                }
                return m.journey.march(
                    s,
                    idx,
                    self.route,
                    self.roads,
                    self.urgent && (leader || m.engineer),
                    now,
                );
            }
            m.gathered = true;
        }
        if !self.start {
            return Order::Act(Action::Wait);
        }
        if self.screen.threatened()
            && let Some(guard) = self.screen.choose(s, idx, m, None, now)
        {
            return Order::Act(Action::Npc(guard));
        }
        let b = &s.sim.living.bots[idx];
        if leader
            && !self.flag
            && !s
                .npc_world
                .siege_runtime
                .hqs
                .contains_key(&(self.castle, self.clan))
            && !m.flag_tried
            && at_camp <= 300.
            && b.spare(2131) >= 300
            && b.mp >= 30.
        {
            return Order::Act(Action::Flag);
        }
        let defense = self.relief.guard(m);
        let within_shot = self
            .rival
            .is_some_and(|flag| distance(here, flag.at) <= skirmish::range(b, now as u64));
        let policy = skirmish::Policy {
            cid: self.castle,
            side: SiegeFaction::Attacker,
            leader: self.lead,
            toward: self.rival.map(|f| f.at),
            post: self.sweep.or(defense),
            defend_seal: false,
            from_wall: false,
        };
        if (!within_shot || b.role == "tank")
            && let Some(order) = self.field.intercept(s, idx, m, policy, now)
        {
            return order;
        }
        if let Some(post) = defense {
            // A returning squad has to march back through the approach,
            // even if it had already reached a tower before the recall.
            m.progress = 0;
            m.seal_wait = None;
            return if distance(here, post) > 450. {
                Order::Move(formation(post, m.id, 48))
            } else {
                Order::Act(Action::Wait)
            };
        }
        if let Some(at) = self.sweep
            && distance(here, at) > 550.
        {
            return Order::Move(formation(at, m.id, 32));
        }
        if let Some(flag) = self.rival {
            return flag.raid(s, self.castle, self.camp, m, here);
        }
        if !self.deployed || (self.flag && m.reserve && !self.outer_open) {
            return Order::Act(Action::Wait);
        }
        if let Some(next) = goals::passed(s, self.legs, m.progress, here) {
            m.progress = next;
        }
        while let Some(leg) = self.legs.get(m.progress).copied() {
            let near = |p, r| distance(here, p) <= r;
            let b = &s.sim.living.bots[idx];
            match leg {
                Leg::Move(p) => {
                    let at = formation(p, m.id, 22);
                    if !near(at, 84.) {
                        return Order::Move(at);
                    }
                }
                Leg::Pull(d) => {
                    if let Some(order) = self.screen.clear_approach(s, idx, m, d, now) {
                        return order;
                    }
                }
                Leg::Sweep { center, bounds } => {
                    if let Some(id) = self.screen.choose(s, idx, m, Some(bounds), now) {
                        if !near(center, 1250.) {
                            return Order::Move(formation(center, m.id, 30));
                        }
                        return Order::Act(Action::Npc(id));
                    }
                }
                Leg::Deploy { door, pad, post } => {
                    if let Some(d) = goals::door(s, door)
                        && !d.open
                        && !d.is_destroyed()
                        && let Some(task) =
                            self.crew.order(m.id, here, d, post, Some(pad), true, true)
                    {
                        return task;
                    }
                }
                Leg::Gate {
                    outer,
                    outside: _,
                    inside: _,
                    door: key,
                    strike,
                    hold,
                    engine,
                } => {
                    let Some(door) = goals::door(s, key) else {
                        return Order::Act(Action::Wait);
                    };
                    if !door.open && !door.is_destroyed() {
                        if let Some(task) = self.crew.order(
                            m.id,
                            here,
                            door,
                            engine::Station {
                                strike,
                                bridge: None,
                            },
                            None,
                            outer,
                            engine,
                        ) {
                            return task;
                        }
                        if door.group == "wall" || !goals::hand(b) {
                            let point = formation(hold, m.id, 44);
                            if !near(point, 120.) {
                                return Order::Move(point);
                            }
                            return Order::Act(Action::Wait);
                        }
                        if !near(strike, 42.) {
                            return Order::Move(strike);
                        }
                        return Order::Act(Action::Door(door.object_id));
                    }
                }
                Leg::Tower {
                    key,
                    point,
                    detail,
                    room,
                } => {
                    // The command party detours to the remaining crystal.
                    // The others may clear the hall and cover the entrances.
                    if (!detail || m.party == self.command)
                        && room.is_none_or(|door| goals::open(s, door))
                        && let Some(id) = goals::tower(s, self.castle, key)
                    {
                        // Tower crystals can sit directly above the courtyard.
                        // Route to the mapped platform, not the NPC's XY floor.
                        let on_deck = here.2.abs_diff(point.2) <= 80 && near(point, 450.);
                        let shot = s.hot_world.get_entity(id).is_some_and(|t| {
                            let to = (t.x as i32, t.y as i32, t.z as i32);
                            let d = f64::from(here.0 - to.0).hypot(f64::from(here.1 - to.1));
                            d <= screen::reach(b, now as u64)
                                && s.geodata.has_line_of_sight(here, to)
                                && s.geodata.can_walk_straight(here, to)
                        });
                        if !on_deck && !shot {
                            return Order::Move(point);
                        }
                        if !blocked(s, b.id, id, now) {
                            return Order::Act(Action::Npc(id));
                        }
                        return if near(point, 56.) {
                            Order::Act(Action::Wait)
                        } else {
                            Order::Move(point)
                        };
                    }
                }
                Leg::Regroup(at) => {
                    if !near(at, 160.) {
                        return Order::Move(at);
                    }
                }
                Leg::Seal(room) => {
                    if let Some(task) = self.clear_hall(s, idx, m, room, now) {
                        return task;
                    }
                }
            }
            m.progress += 1;
        }
        Order::Act(Action::Wait)
    }
}

fn blocked(s: &WorldState, id: i64, npc: u32, now: i64) -> bool {
    s.sim
        .living
        .bot_visibility
        .pve
        .get(&id)
        .is_some_and(|p| p.is_blacklisted(npc, now as u64))
}

impl Army {
    pub fn advance(
        &mut self,
        w: &LoadedWorldData,
        s: &mut WorldState,
        now: i64,
        field: &mut opposition::Field,
    ) {
        if !self.field {
            return;
        }
        let start = now >= self.start
            && s.sim.sieges.iter().any(|c| c.id == self.castle && c.active)
            && s.npc_world
                .siege_runtime
                .initialized_castles
                .contains_key(&self.castle);
        self.casualties(w, s, now);
        let camp = self.roads.camp.unwrap_or_else(|| pos(self.route.camp));
        if self.side == SiegeFaction::Defender {
            self.garrison(w, s, now, field);
            return;
        }
        let crew = if start {
            let crew = engine::Crew::scan(w, s, self, now);
            crew.review(s, self, now);
            crew
        } else {
            engine::Crew::default()
        };
        let mut screen = std::mem::take(&mut self.screen);
        if start {
            screen.collect(s, self)
        }
        let outer_open = self
            .route
            .approaches
            .get(self.march.front)
            .is_some_and(|g| goals::open(s, g.door));
        let flag = castle::has_alive_hq_for_clan(s, self.castle, self.clan);
        if !self.departed && start {
            let gathered = self
                .members
                .iter()
                .filter(|m| m.deployed && m.gathered)
                .count();
            self.departed = gathered * 2 >= self.members.len() || now >= self.start + 90_000;
        }
        let sweep = if start && !castle::targets::rival(s, self.castle, self.clan) {
            field.sweep(s, self.castle, self.clan, camp)
        } else {
            None
        };
        let relief = self.relief(
            s,
            field,
            now,
            outer_open,
            sweep.is_some() || castle::targets::rival(s, self.castle, self.clan),
        );
        let mut scene = Battle {
            crew,
            relief,
            field,
            sweep,
            castle: self.castle,
            clan: self.clan,
            lead: self.leader,
            escort: hall::Escort::new(s, self),
            teleport_room: w
                .castle_services
                .castle(self.castle)
                .and_then(|c| c.mass_bounds),
            command: self
                .members
                .iter()
                .find(|m| m.id == self.leader)
                .map_or(0, |m| m.party),
            route: self.route,
            roads: &mut self.roads,
            urgent: self.start - now <= 180_000,
            legs: &self.march.legs,
            outer_open,
            camp,
            screen: &mut screen,
            flag,
            rival: if start {
                rivals::Flag::nearest(s, self.castle, self.clan, camp)
            } else {
                None
            },
            start,
            deployed: self.departed,
        };
        for m in &mut self.members {
            if !m.deployed {
                continue;
            }
            let Some(&idx) = s.sim.living.by_id.get(&m.id) else {
                continue;
            };
            let b = &s.sim.living.bots[idx];
            if b.dead || m.cast.is_some() {
                continue;
            }
            if s.sim
                .living
                .bot_visibility
                .pve
                .get(&b.id)
                .is_some_and(|p| p.casting())
            {
                continue;
            }
            if s.sim.living.bot_visibility.retaliation_casting(m.id) {
                continue;
            }
            let focus = s.sim.living.bot_visibility.focus(m.id);
            let old = m.action.npc();
            let want = scene.next(s, idx, m, now);
            order(s, idx, m, want, now);
            scene.screen.assign(old, m.action.npc());
            scene
                .field
                .assign(self.clan, focus, s.sim.living.bot_visibility.focus(m.id));
        }
        self.screen = screen;
    }
}
