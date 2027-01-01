//! Static castle geometry for PlayerSiege. An order can refer to either
//! leaf of a gate. Assault positions follow the chosen leaf, while defenders
//! keep a common post. Never infer a walkable passage from a destroyed wall
//! without an authored route.
use crate::{
    campaign::{Campaign, Gate, Objective, campaign},
    catalog_data::{CASTLE_DEFS, CatalogDoorDef, GLUDIO_DEF, PosHead},
    profiles_data::Point3,
};
use std::sync::OnceLock;

pub type Point = (i32, i32, i32);

#[derive(Debug)]
pub struct Layout {
    pub doors: Vec<Door>,
    pub yards: Vec<Yard>,
    pub towers: Vec<Tower>,
    pub artifacts: Vec<Artifact>,
}

#[derive(Debug)]
pub struct Door {
    pub id: u32,
    pub label: String,
    pub map: Point,
    pub wall: bool,
    pub outer: bool,
    pub interior: bool,
    pub passage: u32,
    pub sibling: Option<u32>,
    pub route: Option<&'static Gate>,
    pub outside: Point,
    pub strike: Point,
    pub inside: Option<Point>,
    pub post: Option<Point>,
}

#[derive(Debug)]
pub struct Yard {
    pub index: usize,
    pub center: Point,
    pub bounds: [f64; 6],
    /// Standard inner yard requires the inner gate, not just any opening.
    pub entry: Option<u32>,
}

#[derive(Debug)]
pub struct Tower {
    pub id: u32,
    pub map: Point,
    pub attack: Point,
    pub defense: Point,
    pub suffix: String,
    pub entry: Option<u32>,
}

#[derive(Debug)]
pub struct Artifact {
    pub npc: u32,
    pub map: Point,
    pub anchor: Point,
    pub teleport: Option<Point>,
    pub entry: Option<u32>,
}

fn coords(p: PosHead) -> Point {
    (
        p.loc_x.round() as i32,
        p.loc_y.round() as i32,
        p.loc_z.round() as i32,
    )
}
fn pos(p: Point3) -> Point {
    (
        p.loc_x.round() as i32,
        p.loc_y.round() as i32,
        p.loc_z.round() as i32,
    )
}

fn adjacent(d: &CatalogDoorDef, e: &CatalogDoorDef) -> bool {
    let (a, b) = (d.position, e.position);
    d.group == e.group
        && matches!(d.group, "outer" | "inner")
        && (a.loc_x - b.loc_x).hypot(a.loc_y - b.loc_y) <= 180.
        && (a.loc_z - b.loc_z).abs() <= 24.
}

fn resolve_door(
    plan: &'static Campaign,
    doors: &[CatalogDoorDef],
    d: &CatalogDoorDef,
    required: bool,
) -> Option<Door> {
    if d.invulnerable {
        return None;
    }
    let group: Vec<_> = doors
        .iter()
        .filter(|e| e.group == d.group && !e.invulnerable)
        .collect();
    let leaves: Vec<_> = group.iter().copied().filter(|e| adjacent(d, e)).collect();
    let sibling = if leaves.len() == 2 {
        leaves
            .iter()
            .copied()
            .find(|e| e.id != d.id && group.iter().filter(|x| adjacent(e, x)).count() == 2)
    } else {
        None
    };
    let find = |id| {
        plan.approaches
            .iter()
            .find(|g| g.door == id)
            .map(|g| (true, g))
            .or_else(|| {
                plan.steps.iter().find_map(|s| match s {
                    Objective::Breach(g) if g.door == id => Some((false, g)),
                    _ => None,
                })
            })
    };
    let selected = find(d.id).or_else(|| sibling.and_then(|e| find(e.id)));
    if selected.is_none() && d.group == "service" && !required {
        return None;
    }
    let outer = selected.is_some_and(|(outer, _)| outer);
    let route = selected.map(|(_, g)| g);
    let wall = d.group == "wall";
    let group_name = match d.group {
        "outer" => "Outer gate",
        "inner" => "Inner gate",
        "service" => "Service gate",
        "wall" => "Wall",
        _ => d.group,
    };
    let number = |id| group.iter().position(|e| e.id == id).map(|i| i + 1);
    let (label, passage) = if sibling.is_some() {
        let passage = doors.iter().position(|e| e.id == leaves[0].id)? + 1;
        let extra = if leaves.len() == group.len() {
            String::new()
        } else {
            format!(" {}", number(leaves[0].id)?)
        };
        let side = if d.id == leaves[0].id { 1 } else { 2 };
        (format!("{group_name}{extra} · Side {side}"), passage as u32)
    } else if plan.id == 1 && wall {
        (
            (if d.id == 19210003 {
                "West wall"
            } else {
                "East wall"
            })
            .to_owned(),
            0,
        )
    } else {
        (format!("{group_name} {}", number(d.id)?), 0)
    };
    let map = coords(d.position);
    let (dx, dy) = route
        .filter(|g| g.door != d.id)
        .and(sibling)
        .map_or((0, 0), |leaf| {
            let src = coords(leaf.position);
            (map.0 - src.0, map.1 - src.1)
        });
    let shift = |p| {
        let (x, y, z) = pos(p);
        (x + dx, y + dy, z)
    };
    let outside = route.map_or(map, |g| shift(g.outside));
    Some(Door {
        id: d.id,
        label,
        map,
        wall,
        outer,
        passage,
        sibling: sibling.map(|e| e.id),
        route,
        interior: (!outer && route.is_some())
            || d.interior
            || matches!(d.group, "inner" | "service"),
        outside,
        strike: route.and_then(|g| g.strike).map_or(outside, shift),
        inside: route.and_then(|g| g.inside).map(shift),
        post: route.and_then(|g| g.defense_point.or(g.inside)).map(pos),
    })
}

fn distance(a: PosHead, b: PosHead) -> f64 {
    (a.loc_x - b.loc_x).powi(2) + (a.loc_y - b.loc_y).powi(2) + (a.loc_z - b.loc_z).powi(2)
}
impl Layout {
    pub fn door(&self, id: u32) -> Option<&Door> {
        self.doors.iter().find(|d| d.id == id)
    }
    /// A surviving leaf must not shadow a breach through its twin.
    pub fn breached(&self, id: u32, open: impl Fn(u32) -> bool) -> Option<&Door> {
        let d = self.door(id)?;
        if d.route.is_none() {
            return None;
        }
        if open(id) {
            Some(d)
        } else {
            self.door(d.sibling.filter(|s| open(*s))?)
        }
    }

    fn build(plan: &'static Campaign) -> Self {
        use crate::profiles::{standard_layout, static_profile};
        let id = plan.id;
        let (doors, towers, artifacts) = CASTLE_DEFS.iter().find(|c| c.id == id).map_or(
            (
                GLUDIO_DEF.doors,
                GLUDIO_DEF.towers,
                std::slice::from_ref(&GLUDIO_DEF.artifact),
            ),
            |c| (c.doors, c.towers, c.artifacts),
        );
        let profile = static_profile(if standard_layout(id as i32).is_some() {
            1
        } else {
            id as i32
        })
        .expect("campaign has profile");
        let doors = doors
            .iter()
            .filter_map(|d| {
                resolve_door(
                    plan,
                    doors,
                    d,
                    artifacts.iter().any(|a| a.required_doors.contains(&d.id)),
                )
            })
            .collect();
        let inner = if profile.inner_yard.is_some() {
            plan.steps.iter().find_map(|s| {
                if let Objective::Breach(g) = s {
                    Some(g.door)
                } else {
                    None
                }
            })
        } else {
            None
        };
        let yards = plan
            .steps
            .iter()
            .zip(profile.steps)
            .enumerate()
            .filter_map(|(index, (step, source))| {
                if let Objective::Clear { zone, .. } = step
                    && matches!(source.phase, "courtyard" | "inner_yard")
                {
                    Some(Yard {
                        index,
                        center: pos(zone.point),
                        bounds: zone.bounds,
                        entry: if source.phase == "inner_yard" {
                            inner
                        } else {
                            None
                        },
                    })
                } else {
                    None
                }
            })
            .collect();
        let towers = towers
            .iter()
            // The original Gludio tactics map lists its three life crystals.
            // Extra flame towers in the native world are still real C4 entities.
            .filter(|t| id != GLUDIO_DEF.id || t.npc_id == 12314)
            .map(|t| {
                let map = coords(t.position);
                let step = plan
                    .steps
                    .iter()
                    .zip(profile.steps)
                    .find_map(|(s, raw)| match s {
                        Objective::Tower(step) if step.id as u32 == t.id => {
                            Some((pos(step.point), raw.phase))
                        }
                        _ => None,
                    });
                let attack = step.map_or(map, |s| s.0);
                let defense = profile
                    .crystal_rooms
                    .iter()
                    .find(|r| r.key as u32 == t.id)
                    .map_or(attack, |r| pos(r.post));
                let nearby = artifacts.iter().find(|a| {
                    towers
                        .iter()
                        .filter(|u| u.npc_id == 12314)
                        .min_by(|x, y| {
                            distance(a.position, x.position)
                                .total_cmp(&distance(a.position, y.position))
                        })
                        .is_some_and(|u| u.id == t.id)
                });
                let suffix = match nearby {
                    None => String::new(),
                    Some(_) if artifacts.len() == 1 => " · Near seal artifact".into(),
                    Some(a) => format!(" · Near artifact {}", a.npc_id),
                };
                let entry = if step.is_some_and(|(_, phase)| phase == "inner_tower") {
                    inner
                } else {
                    None
                };
                Tower {
                    id: t.id,
                    map,
                    attack,
                    defense,
                    suffix,
                    entry,
                }
            })
            .collect();
        let artifacts = artifacts
            .iter()
            .map(|a| {
                let npc = a.npc_id;
                let map = coords(a.position);
                let (anchor, teleport) = plan
                    .steps
                    .iter()
                    .find_map(|s| match s {
                        Objective::Seal {
                            artifact,
                            anchor,
                            teleport_approach,
                            ..
                        } if *artifact == npc => Some((pos(*anchor), teleport_approach.map(pos))),
                        _ => None,
                    })
                    .unwrap_or((map, None));
                Artifact {
                    npc,
                    map,
                    anchor,
                    teleport,
                    entry: inner,
                }
            })
            .collect();
        Self {
            doors,
            yards,
            towers,
            artifacts,
        }
    }
}

pub fn layout(id: u32) -> Option<&'static Layout> {
    static MAPS: [OnceLock<Layout>; 8] = [const { OnceLock::new() }; 8];
    let plan = campaign(id)?;
    Some(MAPS.get(id as usize)?.get_or_init(|| Layout::build(plan)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_leaves_one_breach_distinct_strikes_shared_guard_post() {
        let m = layout(1).unwrap();
        let d = m.door(19210001).unwrap();
        let e = m.door(d.sibling.unwrap()).unwrap();
        assert_eq!((e.id, e.sibling, e.passage), (19210002, Some(d.id), 1));
        assert_eq!(e.label, "Outer gate · Side 2");
        assert_eq!(
            (e.outside.0 - d.outside.0, e.strike.0 - d.strike.0),
            (132, 132)
        );
        assert_eq!(d.post, e.post);
        assert_eq!(m.breached(d.id, |id| id == e.id).unwrap().inside, e.inside);
        assert!(m.breached(d.id, |_| false).is_none());
        assert_eq!(m.yards[1].entry, Some(19210005));
        assert_eq!(m.towers[2].suffix, " · Near seal artifact");
    }
    #[test]
    fn single_gates_service_rooms_and_seal_hall_are_not_outer_yards() {
        assert!(layout(0).is_none() && layout(8).is_none());
        for id in 1..=7 {
            let m = layout(id).unwrap();
            assert_eq!(m.yards.len(), if matches!(id, 5 | 7) { 1 } else { 2 });
            for d in &m.doors {
                if let Some(twin) = d.sibling {
                    let other = m.door(twin).unwrap();
                    assert_eq!((other.passage, other.sibling), (d.passage, Some(d.id)));
                }
                if d.route.is_some() {
                    assert!(d.post.is_some());
                }
            }
        }
        let goddard = layout(7).unwrap();
        assert!(goddard.door(24160018).is_none());
        assert_eq!(
            goddard.towers.iter().find(|t| t.id == 1).unwrap().defense,
            (144672, -48512, -1744)
        );
        assert_eq!(
            goddard
                .artifacts
                .iter()
                .filter(|a| a.teleport.is_some())
                .count(),
            2
        );
    }
}
