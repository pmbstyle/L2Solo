//! Layered defender positions from BotDefense.defensePost. Rebuild
//! battlement slots only on a change in the threatened gate or door mask.
use super::*;
use assembly::Army;
use castle::SiegeFaction as Side;
use fight::{Action, Order, distance, formation, location, order};
use goals::pos;
use l2_siege_core::campaign::{Gate, Objective};
use opposition::Field;

#[derive(Default)]
pub(super) struct Garrison {
    front: Option<(u32, i32)>,
    positions: Vec<Point>,
    index: HashMap<i64, usize>,
    sortie: Option<Sortie>,
}

#[derive(Clone, Copy)]
struct Hall {
    at: Point,
    inner: Option<(Point, Point)>,
    exposed: bool,
    marked: bool,
}
struct Lines {
    open: bool,
    front: usize,
    tower: Option<Point>,
    halls: Vec<Hall>,
    under_fire: bool,
}

fn nearby(p: Point, r: f64, field: &Field, cid: u32) -> usize {
    field
        .actors
        .iter()
        .filter(|x| x.cid == cid && x.side == Side::Attacker && distance(p, x.at) <= r)
        .count()
}

fn inner(s: &WorldState, cid: u32, artifact: u32, g: &Gate) -> bool {
    goals::artifact(s, cid, artifact)
        .is_none_or(|a| a.required_doors.is_empty() || a.required_doors.contains(&g.door))
}

impl Lines {
    fn plan(s: &WorldState, route: &Campaign, field: &Field) -> Self {
        let cid = route.id;
        let opened = route
            .approaches
            .iter()
            .position(|g| goals::open(s, g.door))
            .or_else(|| castle::targets::outer_breached(s, cid).then_some(0));
        let pressure = route
            .approaches
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let at = pos(g.outside);
                let count = nearby(at, 1450., field, cid);
                let lost = goals::door(s, g.door).is_some_and(|d| d.hp < d.max_hp);
                ((count, lost, std::cmp::Reverse(i)), i)
            })
            .max_by_key(|p| p.0);
        let under_fire = pressure.is_some_and(|((count, _, _), _)| count > 0);
        let front = opened.unwrap_or_else(|| pressure.map_or(0, |p| p.1));
        let mut halls = Vec::with_capacity(2);
        let mut tower = None;
        for objective in &route.steps {
            match objective {
                Objective::Seal {
                    artifact, anchor, ..
                } => {
                    let art = goals::artifact(s, cid, *artifact);
                    let gate = route.steps.iter().find_map(|v| match v {
                        Objective::Breach(g) if inner(s, cid, *artifact, g) => {
                            Some((pos(g.outside), pos(g.inside.unwrap_or(g.outside))))
                        }
                        _ => None,
                    });
                    halls.push(Hall {
                        at: pos(*anchor),
                        inner: gate,
                        marked: art.is_some_and(|a| a.seal_owner_clan_id > 0),
                        exposed: opened.is_some()
                            && art.is_some_and(|a| {
                                a.required_doors.iter().all(|&id| goals::open(s, id))
                            }),
                    });
                }
                Objective::Tower(t)
                    if tower.is_none() && goals::tower(s, cid, t.id as u32).is_some() =>
                {
                    tower = Some(pos(t.point))
                }
                _ => {}
            }
        }
        if halls.iter().any(|h| !h.marked) {
            halls.retain(|h| !h.marked)
        }
        if halls.iter().any(|h| h.exposed) {
            halls.retain(|h| h.exposed)
        }
        Self {
            open: opened.is_some(),
            front,
            tower,
            halls,
            under_fire,
        }
    }
    fn post(&self, route: &Campaign, party: usize, count: usize) -> Point {
        let hall = self.halls.get(party % self.halls.len().max(1));
        if let Some(h) = hall {
            if h.exposed {
                return h.at;
            }
            if count == 1
                && let Some((_, inside)) = h.inner
            {
                return inside;
            }
        }
        if count >= 3
            && party == count - 2
            && let Some(p) = self.tower
        {
            return p;
        }
        if self.open
            && party > 0
            && let Some((out, _)) = hall.and_then(|h| h.inner)
        {
            return out;
        }
        let gate = &route.approaches[self.front];
        pos(gate.inside.or(gate.defense_point).unwrap_or(gate.outside))
    }
    fn wall(&self) -> bool {
        !self.open && !self.halls.iter().any(|h| h.exposed)
    }
}

fn slots(s: &mut WorldState, cid: u32, g: &Gate) -> Vec<Point> {
    let approach = pos(g.firing_points.first().copied().unwrap_or(g.outside));
    let aims: Vec<Point> = g
        .strike
        .into_iter()
        .chain([g.outside])
        .chain(g.bridge_entry)
        .chain(g.defenses.iter().map(|d| d.rally))
        .chain(
            if g.firing_points.is_empty() {
                &g.counterfire
            } else {
                &g.firing_points
            }
            .iter()
            .copied(),
        )
        .map(pos)
        .collect();
    let mut ranked = Vec::new();
    for guard in &s.npc_world.siege_runtime.guards {
        if guard.castle_id != cid
            || guard.z <= g.outside.loc_z + 96.
            || (guard.x - g.outside.loc_x).hypot(guard.y - g.outside.loc_y) > 850.
        {
            continue;
        }
        let start = (guard.x as i32, guard.y as i32, guard.z as i32);
        for dx in [-32, 0, 32] {
            for dy in [-32, 0, 32] {
                let (reached, p) = s
                    .geodata
                    .walk_straight_end(start, (start.0 + dx, start.1 + dy, start.2));
                if !reached
                    || p.2.abs_diff(start.2) > 32
                    || !s.geodata.is_walkable_stand_point(p.0, p.1, p.2)
                {
                    continue;
                }
                let count = aims
                    .iter()
                    .filter(|&&t| {
                        ((p.0 - t.0) as f64).hypot((p.1 - t.1) as f64) <= 900.
                            && s.geodata.has_line_of_sight(p, t)
                    })
                    .count();
                if count > 0 {
                    ranked.push((std::cmp::Reverse(count), distance(p, approach) as u32, p))
                }
            }
        }
    }
    ranked.sort_unstable();
    let max = ranked.first().map_or(0, |r| r.0.0);
    let mut best = Vec::new();
    for (std::cmp::Reverse(count), _, p) in ranked {
        if count + 1 < max {
            break;
        }
        if best.iter().all(|&v| distance(p, v) >= 32.) {
            best.push(p)
        }
    }
    best
}

struct Sortie {
    flag: rivals::Flag,
    path: Vec<Point>,
    cursors: HashMap<i64, usize>,
    sweep_until: Option<i64>,
    last_progress: i64,
}

impl Garrison {
    pub(super) fn wall(
        &mut self,
        s: &mut WorldState,
        cid: u32,
        gate: &Gate,
        id: i64,
    ) -> Option<Point> {
        let key = (
            gate.door,
            castle::castle_door_geodata_mask(&s.npc_world.siege_runtime, cid),
        );
        if self.front != Some(key) {
            self.front = Some(key);
            self.positions = slots(s, cid, gate);
        }
        if self.positions.is_empty() {
            return None;
        }
        let n = self.index.len();
        let k = *self.index.entry(id).or_insert(n);
        Some(self.positions[k % self.positions.len()])
    }

    fn consider_sortie(&mut self, a: &Army, s: &WorldState, lines: &Lines, f: &Field, now: i64) {
        let cid = a.castle;
        if a.parties.len() < 4
            || !s.sim.sieges.iter().any(|c| c.active && c.id == cid)
            || !lines.open && lines.under_fire
        {
            self.sortie = None;
            return;
        }
        let gate = &a.route.approaches[lines.front];
        let Some(home) = gate.inside.map(pos) else {
            self.sortie = None;
            return;
        };
        let l = &s.sim.living;
        let party = a.parties.len() - 1;
        let rear = lines.post(a.route, party, a.parties.len());
        let holding = a.parties[party].iter().any(|id| {
            l.by_id.get(id).is_some_and(|&i| {
                !l.bots[i].dead
                    && l.bots[i].activity == "siege"
                    && distance(location(&l.bots[i]), rear) < 750.
            })
        });
        let ready = a.parties[1]
            .iter()
            .filter(|&id| {
                l.by_id.get(id).is_some_and(|&i| {
                    !l.bots[i].dead
                        && l.bots[i].activity == "siege"
                        && l.bots[i].hp >= 0.5 * l.bots[i].max_hp
                })
            })
            .count();
        let breached = nearby(home, 1000., f, cid) > 0
            || a.route.steps.iter().any(|obj| match obj {
                Objective::Tower(t) => {
                    goals::tower(s, cid, t.id as u32).is_some()
                        && nearby(pos(t.point), 850., f, cid) > 0
                }
                Objective::Breach(g) => nearby(pos(g.outside), 1000., f, cid) > 0,
                Objective::Seal { point, .. } => nearby(pos(*point), 1000., f, cid) > 0,
                _ => false,
            });
        if !holding || ready < 3 || breached {
            self.sortie = None;
            return;
        }
        if let Some(order) = &mut self.sortie {
            if castle::has_alive_hq_for_clan(s, cid, order.flag.clan) {
                if nearby(order.flag.at, 800., f, cid) <= 2 && now - order.last_progress < 90_000 {
                    return;
                }
            } else if now < *order.sweep_until.get_or_insert(now + 90_000)
                && nearby(order.flag.at, 1050., f, cid) > 0
            {
                return;
            }
            self.sortie = None;
            return;
        }
        let Some(flag) =
            rivals::Flag::unguarded(s, cid, a.clan, home, |p| nearby(p, 800., f, cid) <= 2)
        else {
            return;
        };
        let path = if lines.open {
            [gate.inside, Some(gate.outside), gate.bridge_entry]
                .into_iter()
                .flatten()
                .map(pos)
                .collect()
        } else {
            if a.route.rear_exit.is_empty() {
                return;
            }
            a.route.rear_exit.iter().copied().map(pos).collect()
        };
        self.sortie = Some(Sortie {
            flag,
            path,
            cursors: HashMap::new(),
            sweep_until: None,
            last_progress: now,
        });
    }
}

impl Sortie {
    fn advance(
        &mut self,
        s: &mut WorldState,
        cid: u32,
        idx: usize,
        m: &assembly::Member,
        now: i64,
    ) -> Order {
        let b = &s.sim.living.bots[idx];
        let here = location(b);
        let cursor = self.cursors.entry(m.id).or_default();
        while let Some(&p) = self.path.get(*cursor) {
            if distance(here, p) > 100. {
                return Order::Move(formation(p, m.id, 18));
            }
            *cursor += 1;
            self.last_progress = now;
        }
        if self.sweep_until.is_some() {
            return if distance(here, self.flag.at) > 550. {
                Order::Move(formation(self.flag.at, m.id, 48))
            } else {
                Order::Act(Action::Wait)
            };
        }
        if distance(here, self.flag.at) < 800. {
            self.last_progress = now
        }
        self.flag
            .raid(s, cid, self.path.last().copied().unwrap_or(here), m, here)
    }
}

impl Army {
    pub fn garrison(
        &mut self,
        w: &LoadedWorldData,
        s: &mut WorldState,
        now: i64,
        field: &mut Field,
    ) {
        let lines = Lines::plan(s, self.route, field);
        let mut defense = std::mem::take(&mut self.garrison);
        defense.consider_sortie(self, s, &lines, field, now);
        for m in &mut self.members {
            if !m.deployed {
                continue;
            }
            let Some(&idx) = s.sim.living.by_id.get(&m.id) else {
                continue;
            };
            if s.sim.living.bots[idx].dead || restart::await_platform(w, s, self.castle, idx, now) {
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
            let b = &s.sim.living.bots[idx];
            let here = location(b);
            let raid = m.party == 1 && defense.sortie.is_some();
            let on_wall = lines.wall()
                && self.parties.len() > 1
                && !raid
                && !(self.parties.len() >= 3
                    && m.party == self.parties.len() - 2
                    && lines.tower.is_some())
                && l2_bot_ops_core::bot_roles::is_ranged_role(&b.role);
            let wall = if on_wall {
                defense.wall(s, self.castle, &self.route.approaches[lines.front], m.id)
            } else {
                None
            };
            let post = wall.unwrap_or_else(|| {
                formation(
                    lines.post(self.route, m.party, self.parties.len()),
                    m.id,
                    40,
                )
            });
            let policy = skirmish::Policy {
                cid: self.castle,
                side: Side::Defender,
                leader: self.leader,
                toward: if raid {
                    defense.sortie.as_ref().map(|r| r.flag.at)
                } else {
                    None
                },
                post: (!raid).then_some(post),
                defend_seal: true,
                from_wall: wall.is_some() && distance(here, post) < 120.,
            };
            let want = if let Some(o) = field.intercept(s, idx, m, policy, now) {
                o
            } else if raid && let Some(sortie) = &mut defense.sortie {
                sortie.advance(s, self.castle, idx, m, now)
            } else if distance(here, post) > if wall.is_some() { 28. } else { 90. } {
                Order::Move(post)
            } else {
                Order::Act(Action::Wait)
            };
            order(s, idx, m, want, now);
            field.assign(self.clan, focus, s.sim.living.bot_visibility.focus(m.id));
        }
        self.garrison = defense;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{company, shift};
    use super::*;
    use crate::game_server::teleport::tests::setup_runtime;

    #[test]
    fn goddard_splits_the_garrison_then_defends_the_remaining_hall_until_both_seals_land() {
        let (_dir, rt) = setup_runtime();
        let mut s = rt.state.lock().unwrap();
        let now = s.epoch_now_ms();
        let clan = company(&rt, &mut s, 78, 3, &[5, 17, 2]);
        let id = s.sim.living.bots[0].id;
        let c = s.sim.sieges.iter_mut().find(|c| c.id == 7).unwrap();
        c.active = true;
        c.starts_at = now - 1000;
        c.ends_at = now + 7_200_000;
        c.registrations.push((clan, "attacker".into()));
        castle::ensure_castle_doors(&mut s, 7);
        castle::ensure_castle_structures(&rt.world_data, &mut s, 7);
        tick(&rt.world_data, &rt.store, &mut s, now);
        super::super::tests::sync(&rt, &mut s, now);
        let route = campaign(7).unwrap();
        let field = Field::default();
        let old = Lines::plan(&s, route, &field);
        assert!(!old.open);
        assert_eq!(old.halls.len(), 2);
        for d in s
            .npc_world
            .siege_runtime
            .doors
            .values_mut()
            .filter(|d| d.castle_id == 7 && !d.invulnerable)
        {
            d.hp = 0;
            d.open = true;
        }
        castle::sync_castle_door_geodata_mask(&mut s, 7);
        let towers: Vec<_> = s
            .npc_world
            .siege_runtime
            .towers
            .values()
            .filter(|t| t.castle_id == 7 && t.is_life_tower)
            .map(|t| t.object_id)
            .collect();
        for t in towers {
            castle::on_siege_npc_killed(&mut s, t, now as u64)
        }
        let first = Lines::plan(&s, route, &field);
        assert!(first.open);
        assert!(first.halls.iter().all(|h| h.exposed));
        assert_ne!(first.post(route, 0, 2), first.post(route, 1, 2));
        for (i, npc) in [12832, 12831].into_iter().enumerate() {
            let goal = goals::artifact(&s, 7, npc).unwrap();
            let target = goal.object_id;
            let at = (goal.x as i32, goal.y as i32 + 90, goal.z as i32);
            shift(&mut s, id, at);
            let caster = castle::SiegeCaster::Bot(id as u32);
            let ok = castle::cast_seal_of_ruler_for(
                &rt.world_data,
                &rt.store,
                &mut s,
                caster,
                target,
                true,
                &mut vec![],
            )
            .unwrap();
            let owner = s
                .sim
                .sieges
                .iter()
                .find(|c| c.id == 7)
                .unwrap()
                .owner_clan_id;
            if i == 0 {
                assert!(!ok);
                assert!(owner.is_none());
                let last = Lines::plan(&s, route, &field);
                assert_eq!(last.halls.len(), 1);
                assert_eq!(last.post(route, 0, 2), first.post(route, 1, 2));
                assert!(
                    castle::cast_seal_of_ruler_for(
                        &rt.world_data,
                        &rt.store,
                        &mut s,
                        caster,
                        target,
                        true,
                        &mut vec![]
                    )
                    .is_err()
                );
            } else {
                assert!(ok);
                assert_eq!(owner, Some(clan));
            }
        }
    }

    #[test]
    fn a_breached_outer_gate_redeploys_the_second_line_and_disables_battlement_fire() {
        let (_dir, rt) = setup_runtime();
        let mut s = rt.state.lock().unwrap();
        let clan = company(&rt, &mut s, 65, 1, &[5]);
        let now = s.epoch_now_ms();
        super::super::tests::assemble(&rt, &mut s, clan, now);
        castle::spawn_castle_guards(&rt.world_data, &mut s, 1, None);
        let field = Field::default();
        let route = campaign(1).unwrap();
        let sealed = Lines::plan(&s, route, &field);
        assert!(sealed.wall());
        let gate = &route.approaches[sealed.front];
        assert_eq!(sealed.post(route, 1, 3), sealed.tower.unwrap());
        let mut defense = Garrison::default();
        let p = defense.wall(&mut s, 1, gate, 1).unwrap();
        assert_eq!(defense.wall(&mut s, 1, gate, 1), Some(p));
        let q = defense.wall(&mut s, 1, gate, 2).unwrap();
        assert!(distance(p, q) >= 32.);
        let key = s.npc_world.siege_runtime.door_by_catalog_id[&gate.door];
        s.npc_world.siege_runtime.doors.get_mut(&key).unwrap().open = true;
        let breached = Lines::plan(&s, route, &field);
        assert!(!breached.wall());
        assert!(breached.open);
        assert_ne!(sealed.post(route, 2, 3), breached.post(route, 2, 3));
    }
}
