//! Siege crystals can be only a few hundred units from a bot in XY and
//! still require walking back through the inner gate on a different floor.
//! Only the off-tick geodata worker owns this cache. Nothing here moves a
//! character or bypasses the ordinary stale-result and segment checks.
use super::{Campaign, Point, campaign, goals::pos};
use crate::game_server::geodata::{NativeGeodata, SIEGE_CASTLE_COUNT};
use l2_siege_core::campaign::Objective;
use std::collections::HashMap;

struct Route {
    doors: [i32; SIEGE_CASTLE_COUNT],
    points: Vec<Point>,
}

#[derive(Default)]
pub(in crate::game_server::bots) struct SiegeRoutes {
    // Only the exact tower and seal destinations are cache keys.
    routes: HashMap<Point, Route>,
}

#[derive(Clone, Copy, PartialEq)]
enum Destination {
    Tower,
    Yard,
    Seal,
}

fn destination(goal: Point) -> Option<(&'static Campaign, Destination)> {
    for p in (1..=SIEGE_CASTLE_COUNT).filter_map(|id| campaign(id as u32)) {
        if p.crystals.iter().any(|c| pos(c.point) == goal) {
            return Some((p, Destination::Tower));
        }
        for step in &p.steps {
            let kind = match step {
                Objective::Tower(t) if pos(t.point) == goal => Destination::Tower,
                Objective::Seal { point, artifact, .. }
                    if pos(*point) == goal
                        || super::goals::seal_approach(p.id, *artifact, *point) == goal =>
                {
                    Destination::Seal
                }
                Objective::Clear { zone, .. }
                    if super::fight::distance(pos(zone.point), goal) <= 40. =>
                {
                    Destination::Yard
                }
                Objective::Seal { anchor, .. } if pos(*anchor) == goal => Destination::Yard,
                _ => continue,
            };
            return Some((p, kind));
        }
    }
    None
}

// A gate threshold can have two walkable layers less than a step apart.
// The cell graph from the lower layer may have no exit, while an explicit
// straight leg to the mapped courtyard floor is legal by the C4 walk test.
fn via_yard(
    geo: &mut NativeGeodata,
    p: &Campaign,
    from: Point,
    goal: Point,
    r: f64,
    z: f64,
) -> Option<Vec<Point>> {
    for step in &p.steps {
        let Objective::Clear { zone, .. } = step else {
            continue;
        };
        let (x, y, h) = pos(zone.point);
        if super::fight::distance(from, (x, y, h)) > 600. {
            continue;
        }
        let Some(floor) = geo.floor_z(x, y, h) else {
            continue;
        };
        let at = (x, y, floor);
        if at == from || at == goal || h.abs_diff(floor) > 64 || !geo.can_walk_straight(from, at) {
            continue;
        }
        if let Some(mut points) = geo.find_path_with_options(at, goal, 24_000, r, z) {
            // A* smooths its first leg from the exact start. Its first
            // returned point is the cell centre, which can be on the
            // wrong side of a corner. Join from the actual yard point.
            if points.len() >= 2 && geo.can_walk_straight(at, points[1]) {
                points[0] = at;
            } else if points.first() != Some(&at) {
                points.insert(0, at)
            }
            return Some(points);
        }
    }
    None
}

impl SiegeRoutes {
    pub(in crate::game_server::bots) fn path(
        &mut self,
        geo: &mut NativeGeodata,
        from: Point,
        goal: Point,
    ) -> Option<Vec<Point>> {
        let Some((p, kind)) = destination(goal) else {
            return geo.find_path(from, goal);
        };
        let doors = geo.shared_barriers().snapshot().1;
        if let Some(entry) = self.routes.get(&goal)
            && entry.doors == doors
            && let Some(join) = entry.points.iter().take(6).rposition(|&p| {
                p.2.abs_diff(from.2) <= 80
                    && p.0.abs_diff(from.0) <= 768
                    && p.1.abs_diff(from.1) <= 768
                    && geo.can_walk_straight(from, p)
            })
        {
            return Some(entry.points[join..].to_vec());
        }
        // The artifact sits on a raised platform. Ordinary Z tolerance
        // can stop the leader under it with no way to see the seal.
        let (r, z) = match kind {
            Destination::Tower => (48., 80.),
            Destination::Seal => (16., 40.),
            Destination::Yard => (40., 40.),
        };
        let path = geo
            .find_path_with_options(from, goal, 24_000, r, z)
            .or_else(|| via_yard(geo, p, from, goal, r, z))
            // BotAssault.approachTower only escalates after a miss.
            .or_else(|| geo.find_path_with_options(from, goal, 120_000, r, z))?;
        if kind != Destination::Yard
            && !path.is_empty()
            && doors == geo.shared_barriers().snapshot().1
        {
            self.routes.insert(
                goal,
                Route {
                    doors,
                    points: path.clone(),
                },
            );
        }
        Some(path)
    }
}
