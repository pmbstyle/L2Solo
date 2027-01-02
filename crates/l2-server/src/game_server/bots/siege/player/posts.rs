//! BotSiegeTargets.clearTargets. Cache firing solutions by original guard
//! post and current door mask. Guard slots shift when another siege ends,
//! so resolve their live object IDs on every refresh.
use super::*;
use crate::game_server::geodata::{NativeGeodata, SIEGE_CASTLE_COUNT};
use fight::{distance, in_post};
use l2_siege_core::tactics::{Door, Yard};

#[derive(Debug, Clone)]
pub(super) struct Guard {
    pub id: u32,
    pub points: Arc<[Point]>,
    pub ground: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Sector {
    Door(&'static Door),
    Yard(&'static Yard, &'static Door),
}
type Options = Option<(Arc<[Point]>, bool)>;
struct Slots {
    origin: Point,
    firing: Vec<Point>,
    guards: HashMap<Point, Options>,
}
#[derive(Default)]
pub(super) struct Roster {
    masks: [i32; SIEGE_CASTLE_COUNT],
    slots: HashMap<(u32, u32, u32), Slots>,
}

pub(super) use castle::transport::field as in_field;
pub(super) fn inside(cid: u32, p: Point) -> bool {
    castle::castle_grounds_zone(cid)
        .is_some_and(|z| castle::zone_contains(z, p.0.into(), p.1.into(), p.2.into()))
}

impl Slots {
    fn new(geo: &mut NativeGeodata, cid: u32, sector: Sector) -> Self {
        let mut firing = Vec::new();
        let origin = match sector {
            Sector::Door(d) => {
                if let Some(g) = d.route {
                    firing.extend(
                        g.counterfire
                            .iter()
                            .chain(&g.firing_points)
                            .copied()
                            .map(goals::pos),
                    );
                    for z in &g.defenses {
                        firing.extend(
                            [z.muster, z.rally, z.point]
                                .into_iter()
                                .chain(z.flanks.iter().copied())
                                .map(goals::pos),
                        );
                    }
                }
                d.outside
            }
            Sector::Yard(z, d) => {
                firing.extend(d.inside);
                z.center
            }
        };
        firing.push(origin);
        let interior = inside(cid, origin);
        for radius in [240., 480.] {
            for i in 0..8 {
                let (sin, cos) = (i as f64 * std::f64::consts::FRAC_PI_4).sin_cos();
                let want = (
                    origin.0 + (radius * cos).round() as i32,
                    origin.1 + (radius * sin).round() as i32,
                    origin.2,
                );
                let (reached, p) = geo.walk_straight_end(origin, want);
                if reached
                    && p.2.abs_diff(origin.2) <= 64
                    && in_field(cid, p)
                    && inside(cid, p) == interior
                {
                    firing.push(p);
                }
            }
        }
        firing.dedup();
        Self {
            origin,
            firing,
            guards: HashMap::new(),
        }
    }
    fn options(&mut self, geo: &mut NativeGeodata, cid: u32, sector: Sector, at: Point) -> Options {
        let origin = self.origin;
        self.guards
            .entry(at)
            .or_insert_with(|| {
                let mut points = Vec::new();
                for &p in &self.firing {
                    if at.2 - p.2 >= 96
                        && f64::from(at.0 - p.0).hypot(f64::from(at.1 - p.1)) <= 850.
                        && geo.has_line_of_sight(p, at)
                    {
                        points.push(p);
                    }
                }
                if !points.is_empty() {
                    return Some((points.into(), false));
                }
                match sector {
                    Sector::Door(d) => {
                        if let Some(z) = d
                            .route
                            .and_then(|g| g.defenses.iter().find(|z| in_post(at, z.bounds)))
                        {
                            points.push(goals::pos(z.point));
                            points.extend(z.flanks.iter().copied().map(goals::pos));
                            points.push(goals::pos(z.rally));
                        }
                    }
                    Sector::Yard(z, _) => {
                        if in_post(at, z.bounds) {
                            points.push(z.center);
                        }
                    }
                }
                if points.is_empty()
                    && (distance(origin, at) > 550.
                        || !(origin.2.abs_diff(at.2) < 96
                            && inside(cid, at) == inside(cid, origin)
                            && geo.has_line_of_sight(origin, at)
                            || geo.can_walk_straight(origin, at)))
                {
                    return None;
                }
                if points.last() != Some(&origin) {
                    points.push(origin);
                }
                Some((points.into(), true))
            })
            .clone()
    }
}

impl Roster {
    pub fn live(
        &mut self,
        geo: &mut NativeGeodata,
        rt: &castle::SiegeRuntimeState,
        cid: u32,
        sector: Sector,
    ) -> Vec<Guard> {
        let mut live = rt
            .guards
            .iter()
            .filter(|g| g.castle_id == cid && !g.dead && g.object_id.is_some())
            .peekable();
        if live.peek().is_none() {
            return Vec::new();
        }
        let masks = geo.shared_barriers().snapshot().1;
        if masks != self.masks {
            self.slots.clear();
            self.masks = masks;
        }
        let key = match sector {
            Sector::Door(d) => (cid, d.id, 0),
            Sector::Yard(y, d) => (cid, d.id, y.index as u32 + 1),
        };
        let slots = self
            .slots
            .entry(key)
            .or_insert_with(|| Slots::new(geo, cid, sector));
        live.filter_map(|g| {
            let (points, ground) =
                slots.options(geo, cid, sector, (g.x as i32, g.y as i32, g.z as i32))?;
            Some(Guard {
                id: g.object_id?,
                points,
                ground,
            })
        })
        .collect()
    }
}
