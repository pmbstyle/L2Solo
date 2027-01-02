//! The player chooses the objective. The same movement workers, combat
//! rules, paid engine casts and restart queues serve both kinds of army.
use super::*;
use assembly::Member;
use fight::{Action, Order, distance, formation, location};
use l2_siege_core::tactics::{Door, layout};
use orders::Kind;
use targets::{Site, Target};

const WAIT: Order = Order::Act(Action::Wait);

fn at(here: Point, goal: Point, r: f64) -> Order {
    if distance(here, goal) > r {
        Order::Move(goal)
    } else {
        WAIT
    }
}

fn before(here: Point, to: Point, heading: i32) -> bool {
    let (sin, cos) = (f64::from(heading) * std::f64::consts::PI / 32768.).sin_cos();
    f64::from(to.0 - here.0) * cos + f64::from(to.1 - here.1) * sin > 80.
}

fn approach(m: &mut Member, here: Point, d: &Door, deploy: bool) -> Option<Order> {
    let g = d.route?;
    // A crossing via bridge and an assault from the outside share only
    // the approach. Engineers halt on their pad before entering the bridge.
    let steps = g
        .via
        .iter()
        .copied()
        .chain(g.bridge_entry.filter(|_| !deploy))
        .map(goals::pos);
    for (i, point) in steps.enumerate() {
        if i < m.progress {
            continue;
        }
        if distance(here, point) > 85.
            && distance(here, d.outside) > distance(point, d.outside) + 70.
        {
            return Some(Order::Move(point));
        }
        m.progress = i + 1;
    }
    None
}

fn cross(m: &mut Member, here: Point, d: &Door) -> Option<Order> {
    let Some(inside) = d.inside else { return None };
    let (dx, dy) = (
        f64::from(inside.0 - d.outside.0),
        f64::from(inside.1 - d.outside.1),
    );
    let remaining = (f64::from(inside.0 - here.0) * dx + f64::from(inside.1 - here.1) * dy)
        / dx.hypot(dy).max(1.);
    if remaining <= 60. && distance(here, inside) <= 240. {
        return None;
    }
    if remaining > dx.hypot(dy) + 40. {
        if let Some(step) = approach(m, here, d, false) {
            return Some(step);
        }
        return Some(Order::Move(d.outside));
    }
    Some(Order::Move(inside))
}

fn passage(
    s: &WorldState,
    cid: u32,
    heading: i32,
    m: &mut Member,
    here: Point,
    t: &Target,
) -> Option<Order> {
    let map = layout(cid)?;
    if t.interior && !posts::inside(cid, here) {
        let Some(d) = targets::entrance(map, None, |id| goals::open(s, id)) else {
            m.status = "siege_waiting_for_breach";
            return Some(WAIT);
        };
        if let Some(step) = cross(m, here, d) {
            return Some(step);
        }
    }
    if let Some(key) = t.entry
        && let Some(door) = map.door(key)
        && door.inside.is_some_and(|p| before(here, p, heading))
    {
        if let Some(d) = map.breached(key, |id| goals::open(s, id)) {
            return cross(m, here, d);
        }
        m.status = "siege_waiting_for_breach";
        return Some(at(here, formation(door.outside, m.id, 40), 96.));
    }
    None
}

struct Scene<'a> {
    cid: u32,
    side: Side,
    leader: i64,
    commander: Point,
    camp: Point,
    route: &'static Campaign,
    field: &'a mut opposition::Field,
    screen: &'a mut screen::Screen,
    garrison: &'a mut defense::Garrison,
    roads: &'a mut travel::Roads,
    crew: engine::Crew,
    target: Option<&'a Target>,
    kind: Option<Kind>,
    clear: &'a mut clear::Watch,
    assembling: bool,
    rival: Option<rivals::Flag>,
}

impl Scene<'_> {
    fn next(&mut self, s: &mut WorldState, idx: usize, m: &mut Member, now: i64) -> Order {
        let b = &s.sim.living.bots[idx];
        let here = location(b);
        let cid = self.cid;
        if self.assembling {
            m.status = "siege_assembling";
            return WAIT;
        }
        if !posts::in_field(cid, here) {
            m.status = "siege_returning";
            m.progress = 0;
            return m.journey.march(s, idx, self.route, self.roads, false, now);
        }
        m.gathered = true;
        let active = self.target;
        let hold = self.kind == Some(Kind::Hold);
        let clearing = self.kind == Some(Kind::Clear);
        let golem = self.kind == Some(Kind::Golem);
        let defender = self.side == Side::Defender;
        let field_post = posts::in_field(cid, self.commander).then_some(self.commander);
        let mut goal = active.map(|t| if hold { t.hold } else { t.point });
        let mut wall = None;
        if defender
            && hold
            && let Some(t) = active
            && let Site::Gate(d) = t.site
            && d.outer
            && l2_bot_ops_core::bot_roles::is_ranged_role(&b.role)
            && let Some(g) = d.route
            && !goals::open(s, d.id)
            && !d.sibling.is_some_and(|id| goals::open(s, id))
        {
            wall = self.garrison.wall(s, cid, g, m.id);
            goal = wall.or(goal);
        }
        let policy = skirmish::Policy {
            cid,
            side: self.side,
            leader: self.leader,
            toward: if hold { None } else { goal },
            post: if hold {
                goal
            } else if active.is_none() {
                field_post
            } else {
                None
            },
            defend_seal: defender,
            from_wall: wall.is_some_and(|p| distance(here, p) < 120.),
        };
        if let Some(order) = self.field.intercept(s, idx, m, policy, now) {
            m.status = "siege_field_combat";
            return order;
        }
        if !defender
            && !m.engineer
            && self.screen.threatened()
            && let Some(id) = self.screen.choose(s, idx, m, None, now)
        {
            m.status = "siege_clearing_approach";
            return Order::Act(Action::Npc(id));
        }
        let (Some(t), Some(post)) = (active, goal) else {
            m.status = "siege_field_duty";
            return field_post.map_or(WAIT, |p| at(here, formation(p, m.id, 78), 140.));
        };
        if !defender
            && !clearing
            && !(hold && t.row.key == "camp")
            && !matches!(t.site, Site::Flag(_))
            && let Some(flag) = self.rival
        {
            m.status = "siege_attacking_flag";
            return flag.raid(s, cid, self.camp, m, here);
        }
        m.status = if golem && self.crew.controller.is_none() {
            "siege_waiting_for_engineer"
        } else {
            "siege_moving_to_target"
        };
        if !defender {
            if let Some(step) = passage(s, cid, self.route.heading, m, here, t) {
                return step;
            }
            if let Site::Gate(d) = t.site
                && d.outer
                && !posts::inside(cid, here)
                && let Some(step) =
                    approach(m, here, d, golem && self.crew.controller == Some(m.id))
            {
                return step;
            }
        }
        if clearing {
            if let Some(order) = self.clear.engage(s, idx, t, now) {
                m.status = "siege_clearing_approach";
                return order;
            }
            m.status = "siege_waiting_for_ranged";
            return at(here, formation(post, m.id, 40), 150.);
        }
        if !hold {
            match t.site {
                Site::Gate(d) => {
                    let Some(door) = goals::door(s, d.id).filter(|x| !x.is_destroyed() && !x.open)
                    else {
                        return WAIT;
                    };
                    if golem {
                        let Some(g) = d.route else {
                            return WAIT;
                        };
                        let pad = g.golem_deploy.map(goals::pos);
                        let station = engine::Station {
                            strike: d.strike,
                            bridge: g.bridge_entry.map(goals::pos),
                        };
                        if let Some(order) = self
                            .crew
                            .order(m.id, here, door, station, pad, d.outer, true)
                        {
                            m.status = "siege_engineer";
                            return order;
                        }
                        if let Some(task) = self.clear.engage(s, idx, t, now) {
                            m.status = "siege_clearing_approach";
                            return task;
                        }
                        let cover = g
                            .firing_points
                            .first()
                            .copied()
                            .map(goals::pos)
                            .unwrap_or(d.outside);
                        return at(here, formation(cover, m.id, 44), 100.);
                    }
                    if goals::hand(&s.sim.living.bots[idx]) && !d.wall {
                        if distance(here, d.strike) > 40. {
                            return Order::Move(d.strike);
                        }
                        m.status = "siege_attacking_target";
                        return Order::Act(Action::Door(door.object_id));
                    }
                    if let Some(order) = self.clear.engage(s, idx, t, now) {
                        m.status = "siege_clearing_approach";
                        return order;
                    }
                }
                Site::Tower(Some(id)) | Site::Flag(id) => {
                    let b = &s.sim.living.bots[idx];
                    let high = here.2.abs_diff(t.point.2) > 80;
                    let reach = screen::reach(b, now as u64);
                    let in_range = reach > 0.
                        && distance(here, t.row.at) <= reach
                        && s.geodata.has_line_of_sight(here, t.row.at);
                    if !in_range && (high || distance(here, t.point) > 450.) {
                        return Order::Move(t.point);
                    }
                    m.status = "siege_attacking_target";
                    return Order::Act(Action::Npc(id));
                }
                Site::Post | Site::Tower(None) => (),
            }
        }
        let wait = if let Some(wall) = wall {
            at(here, wall, 24.)
        } else {
            at(here, formation(post, m.id, 38), 85.)
        };
        if matches!(wait, Order::Act(_)) {
            m.status = if defender {
                "siege_defend_position"
            } else {
                "siege_order_hold"
            };
        }
        wait
    }
}

impl Force {
    pub(in crate::game_server::bots::siege) fn advance(
        &mut self,
        w: &LoadedWorldData,
        s: &mut WorldState,
        now: i64,
        field: &mut opposition::Field,
    ) {
        let a = &mut self.army;
        a.casualties(w, s, now);
        let camp = s
            .npc_world
            .siege_runtime
            .hqs
            .get(&(a.castle, a.clan))
            .filter(|h| h.alive)
            .map_or_else(
                || goals::pos(a.route.camp),
                |h| (h.x as i32, h.y as i32, h.z as i32),
            );
        a.roads.camp = Some(camp);
        let kind = self.task.as_ref().map(|t| t.order.kind);
        let target = self.task.as_ref().and_then(|t| t.target());
        let crew = if kind == Some(Kind::Golem) {
            engine::Crew::scan(w, s, a, now)
        } else {
            Default::default()
        };
        self.controller = crew.controller;
        let mut screen = std::mem::take(&mut a.screen);
        if a.side == Side::Attacker && !self.assembling {
            screen.collect(s, a);
        }
        let mut scene = Scene {
            cid: a.castle,
            side: a.side,
            leader: a.leader,
            commander: self.commander,
            camp,
            route: a.route,
            field,
            screen: &mut screen,
            garrison: &mut a.garrison,
            roads: &mut a.roads,
            crew,
            target,
            kind,
            clear: &mut self.clear,
            assembling: self.assembling,
            rival: rivals::Flag::nearest(s, a.castle, a.clan, camp),
        };
        for m in &mut a.members {
            if !m.deployed {
                continue;
            }
            let Some(&idx) = s.sim.living.by_id.get(&m.id) else {
                continue;
            };
            if s.sim.living.bots[idx].dead
                || a.side == Side::Defender && restart::await_platform(w, s, a.castle, idx, now)
            {
                m.status = "siege_returning";
                m.action = Action::Wait;
                s.sim.living.bot_visibility.end_siege(m.id);
                continue;
            }
            let v = &s.sim.living.bot_visibility;
            if m.cast.is_some()
                || v.retaliation_casting(m.id)
                || v.pve.get(&m.id).is_some_and(|p| p.casting())
            {
                continue;
            }
            let focus = v.focus(m.id);
            let old = m.action.npc();
            let want = scene.next(s, idx, m, now);
            fight::order(s, idx, m, want, now);
            scene.screen.assign(old, m.action.npc());
            scene
                .field
                .assign(a.clan, focus, s.sim.living.bot_visibility.focus(m.id));
        }
        a.screen = screen;
    }
}
