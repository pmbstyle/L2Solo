//! PlayerSiege.resolve. The map advertises choices. The server resolves keys
//! again on use and never takes object IDs or coordinates from the client.
use super::*;
use l2_siege_core::tactics::{self, Door, Layout};
use posts::{Roster as Posts, Sector};

#[derive(Clone, Copy, Debug)]
pub(super) enum Site {
    Gate(&'static Door),
    Tower(Option<u32>),
    Flag(u32),
    Post,
}
#[derive(Debug)]
pub(super) struct Target {
    pub row: wire::Target,
    pub point: Point,
    pub hold: Point,
    pub site: Site,
    pub guards: Vec<posts::Guard>,
    pub interior: bool,
    pub entry: Option<u32>,
}

impl Target {
    pub fn objective(&self) -> orders::Objective<'_> {
        let bits = self.row.flags;
        orders::Objective {
            key: &self.row.key,
            done: bits & wire::DONE != 0,
            wall: bits & wire::WALL != 0,
            hold_only: bits & wire::HOLD_ONLY != 0,
            golem: bits & wire::GOLEM != 0,
            clear: bits & wire::CLEAR != 0,
        }
    }

    fn at(key: impl Into<String>, label: impl Into<String>, point: Point) -> Self {
        Self {
            row: wire::Target {
                key: key.into(),
                label: label.into(),
                at: point,
                flags: 0,
            },
            point,
            hold: point,
            site: Site::Post,
            guards: Vec::new(),
            interior: false,
            entry: None,
        }
    }
    fn clear(&mut self, guards: Vec<posts::Guard>) {
        if !guards.is_empty() {
            self.row.flags |= wire::CLEAR;
            self.guards = guards;
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct Board {
    pub targets: Vec<Target>,
}
impl Board {
    pub fn get(&self, key: &str) -> Option<&Target> {
        self.targets.iter().find(|t| t.row.key == key)
    }

    pub fn read(
        s: &mut WorldState,
        cid: u32,
        clan: i64,
        defending: bool,
        cache: &mut Posts,
    ) -> Self {
        let Some(map) = tactics::layout(cid) else {
            return Self::default();
        };
        let Some(c) = s.sim.sieges.iter().find(|c| c.id == cid) else {
            return Self::default();
        };
        let active = c.active;
        let rt = &s.npc_world.siege_runtime;
        let mut targets = Vec::with_capacity(24);
        let open = |id| {
            active
                && rt
                    .door_by_catalog_id
                    .get(&id)
                    .and_then(|k| rt.doors.get(k))
                    .is_some_and(|d| d.open || d.is_destroyed())
        };
        let hq_point = |hq: &castle::SiegeHqState| (hq.x as i32, hq.y as i32, hq.z as i32);
        if !defending && let Some(hq) = rt.hqs.get(&(cid, clan)).filter(|h| h.alive) {
            targets.push(Target::at("camp", "Own headquarters", hq_point(hq)));
        }
        let mut cleared = Vec::new();
        for door in &map.doors {
            let breached = map.breached(door.id, open);
            let label = if defending && breached.is_some() {
                format!("Breach · {}", door.label)
            } else {
                door.label.clone()
            };
            let point = if defending {
                let Some(p) = door.post else { continue };
                p
            } else {
                door.outside
            };
            let mut t = Target::at(format!("door-{}", door.id), label, point);
            t.row.at = door.map;
            t.site = Site::Gate(door);
            t.row.flags = door.passage << wire::PASSAGE_SHIFT;
            if door.passage > 0 && (open(door.id) || door.sibling.is_some_and(open)) {
                t.row.flags |= wire::PASSAGE_OPEN;
            }
            if door.wall {
                t.row.flags |= wire::WALL;
            }
            if defending {
                t.row.flags |= wire::HOLD_ONLY;
            } else {
                t.interior = door.interior;
                t.hold = breached.and_then(|g| g.inside).unwrap_or(t.point);
                if door.route.is_some() {
                    t.row.flags |= wire::GOLEM;
                    t.clear(cache.live(&mut s.geodata, rt, cid, Sector::Door(door)));
                }
                if rt
                    .door_by_catalog_id
                    .get(&door.id)
                    .and_then(|k| rt.doors.get(k))
                    .is_some_and(|x| x.is_destroyed())
                {
                    t.row.flags |= wire::DONE;
                    if !t.guards.is_empty() {
                        let mut guards = Target::at(
                            format!("guards-{}", door.id),
                            format!("{} guards", door.label),
                            t.point,
                        );
                        guards.interior = t.interior;
                        guards.row.flags = wire::HOLD_ONLY;
                        guards.clear(t.guards.clone());
                        cleared.push(guards);
                    }
                }
            }
            targets.push(t);
        }
        targets.extend(cleared);
        if !defending {
            for yard in &map.yards {
                let Some(through) = entrance(map, yard.entry, open) else {
                    continue;
                };
                let label = if yard.entry.is_some() {
                    "Inner courtyard guards"
                } else {
                    "Courtyard guards"
                };
                let mut t = Target::at(format!("yard-{}", yard.index), label, yard.center);
                t.interior = true;
                t.entry = yard.entry;
                t.row.flags = wire::HOLD_ONLY;
                t.clear(cache.live(&mut s.geodata, rt, cid, Sector::Yard(yard, through)));
                targets.push(t);
            }
        }
        for tower in &map.towers {
            let live = rt
                .towers
                .values()
                .find(|t| t.castle_id == cid && t.tower_id == tower.id);
            let dead = live.is_some_and(|t| !t.alive);
            if defending && dead {
                continue;
            }
            let noun = if defending { "Crystal" } else { "Tower" };
            let label = format!("{noun} {}{}", tower.id, tower.suffix);
            let mut t = Target::at(
                format!("tower-{}", tower.id),
                label,
                if defending {
                    tower.defense
                } else {
                    tower.attack
                },
            );
            t.row.at = tower.map;
            t.interior = true;
            t.entry = tower.entry;
            t.site = Site::Tower(live.filter(|t| t.alive).map(|t| t.object_id));
            if defending {
                t.row.flags |= wire::HOLD_ONLY;
            }
            if dead {
                t.row.flags |= wire::DONE;
            }
            targets.push(t);
        }
        for a in &map.artifacts {
            let mut label = String::from("Seal artifact");
            if map.artifacts.len() > 1 {
                label.push_str(&format!(" {}", a.npc));
            }
            let mut t = Target::at(format!("artifact-{}", a.npc), label, a.anchor);
            t.row.at = a.map;
            t.interior = true;
            t.entry = a.entry;
            t.row.flags = wire::HOLD_ONLY;
            targets.push(t);
        }
        if defending {
            for a in &map.artifacts {
                if let Some(point) = a.teleport {
                    let mut label = String::from("Teleport approach");
                    if map.artifacts.len() > 1 {
                        label.push_str(&format!(" · {}", a.npc));
                    }
                    let mut t = Target::at(format!("teleport-{}", a.npc), label, point);
                    t.row.flags = wire::HOLD_ONLY;
                    targets.push(t);
                }
            }
        }

        let mut flags = Vec::new();
        let mut last = None;
        for (&(castle_id, id), hq) in &rt.hqs {
            if castle_id != cid
                || id == clan
                || (defending
                    && castle::siege_side(c, rt, id) != Some(castle::SiegeFaction::Attacker))
            {
                continue;
            }
            if hq.alive {
                if let Some((&oid, _)) = rt.hq_by_object_id.iter().find(|&(_, v)| *v == (cid, id)) {
                    let mut t = Target::at(
                        format!("flag-{id}"),
                        format!("Rival headquarters {id}"),
                        hq_point(hq),
                    );
                    t.site = Site::Flag(oid);
                    flags.push((id, t));
                }
            } else if defending && active {
                last = last.max(Some((hq.fallen_at, std::cmp::Reverse(id), hq_point(hq))));
            }
        }
        if flags.is_empty()
            && let Some((_, std::cmp::Reverse(id), at)) = last
        {
            targets.push(Target::at(
                format!("field-{id}"),
                "Pursue surviving attackers",
                at,
            ));
        }
        flags.sort_unstable_by_key(|p| p.0);
        targets.extend(flags.into_iter().map(|(_, t)| t));
        Self { targets }
    }
}

pub(super) fn entrance(
    map: &Layout,
    inner: Option<u32>,
    open: impl Fn(u32) -> bool,
) -> Option<&Door> {
    match inner {
        Some(id) => map.breached(id, open),
        None => map.doors.iter().find(|d| d.outer && open(d.id)),
    }
}
