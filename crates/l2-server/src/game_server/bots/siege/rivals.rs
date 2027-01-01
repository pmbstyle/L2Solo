//! Allocate non-overlapping camps before muster. A player applicant owns
//! the default rally until an actual flag gives us a better position.
use super::*;
use castle::{SiegeFaction, SiegeHqState};
use fight::{Action, Order, distance, formation};
use goals::pos;

fn hq_pos(h: &SiegeHqState) -> Point {
    (h.x.round() as i32, h.y.round() as i32, h.z.round() as i32)
}

fn ground(w: &LoadedWorldData, s: &mut WorldState, p: Point) -> bool {
    let wet =
        |(x, y, z): Point| l2_world_data::zones::point_in_water_zones(&w.water_zones, x, y, z);
    if wet(p) || !s.geodata.is_walkable_stand_point(p.0, p.1, p.2) {
        return false;
    }
    for (dx, dy) in [
        (128, 0),
        (-128, 0),
        (0, 128),
        (0, -128),
        (90, 90),
        (-90, 90),
        (90, -90),
        (-90, -90),
    ] {
        let (x, y) = (p.0 + dx, p.1 + dy);
        let z = s.geodata.floor_z(x, y, p.2).unwrap_or(p.2);
        if z.abs_diff(p.2) > 64 || wet((x, y, z)) || !s.geodata.can_walk_straight(p, (x, y, z)) {
            return false;
        }
    }
    true
}

fn site(
    w: &LoadedWorldData,
    s: &mut WorldState,
    cid: u32,
    origin: Point,
    occupied: &[Point],
) -> Option<Point> {
    let radii: &[i32] = if occupied.is_empty() {
        &[0, 192, 384, 768, 1280, 1920, 2560]
    } else {
        &[2560, 3200, 3840, 2240]
    };
    for &r in radii {
        let gap = if r >= 2560 { 2400. } else { 2000. };
        for i in 0..if r == 0 { 1 } else { 64 } {
            let a = i as f64 * std::f64::consts::TAU / 64.;
            let x = origin.0 + (r as f64 * a.cos()).round() as i32;
            let y = origin.1 + (r as f64 * a.sin()).round() as i32;
            if occupied
                .iter()
                .any(|&o| distance((x, y, origin.2), o) < gap - 128.)
            {
                continue;
            }
            let z = if r == 0 {
                origin.2
            } else {
                s.geodata.floor_z(x, y, origin.2).unwrap_or(origin.2)
            };
            let p = (x, y, z);
            if castle::transport::camp(cid, p)
                && !occupied.iter().any(|&o| distance(p, o) < gap)
                && ground(w, s, p)
                && (r == 0 || s.geodata.can_walk_straight(origin, p))
            {
                return Some(p);
            }
        }
    }
    None
}

impl Director {
    pub fn camps(&mut self, w: &LoadedWorldData, s: &mut WorldState, now: i64) {
        for i in 0..self.armies.len() {
            let a = &self.armies[i];
            if a.side != SiegeFaction::Attacker || a.roads.camp.is_some() || now < a.site_retry {
                continue;
            }
            let cid = a.castle;
            let origin = pos(a.route.camp);
            let flags = &s.npc_world.siege_runtime.hqs;
            let occupied: Vec<_> = s
                .sim
                .sieges
                .iter()
                .filter(|c| c.id == cid)
                .flat_map(|c| c.registrations.iter())
                .filter(|(id, side)| *id != a.clan && side == "attacker")
                .map(|&(id, _)| {
                    flags
                        .get(&(cid, id))
                        .map(hq_pos)
                        .or_else(|| {
                            self.armies
                                .iter()
                                .find(|a| a.clan == id && a.castle == cid)
                                .and_then(|a| a.roads.camp)
                        })
                        .unwrap_or(origin)
                })
                .collect();
            let site = flags
                .get(&(cid, a.clan))
                .map(hq_pos)
                .or_else(|| site(w, s, cid, origin, &occupied));
            self.armies[i].roads.camp = site;
            self.armies[i].site_retry = now + 60_000;
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Flag {
    pub id: u32,
    pub clan: i64,
    pub at: Point,
}
impl Flag {
    pub fn nearest(s: &WorldState, cid: u32, clan: i64, camp: Point) -> Option<Self> {
        Self::unguarded(s, cid, clan, camp, |_| true)
    }
    pub fn unguarded(
        s: &WorldState,
        cid: u32,
        clan: i64,
        camp: Point,
        accept: impl Fn(Point) -> bool,
    ) -> Option<Self> {
        let rt = &s.npc_world.siege_runtime;
        let home = rt.hqs.get(&(cid, clan)).map(hq_pos).unwrap_or(camp);
        rt.hq_by_object_id
            .iter()
            .filter_map(|(&id, &(c, owner))| {
                if c != cid || owner == clan {
                    return None;
                }
                let h = rt.hqs.get(&(cid, owner))?;
                (h.alive && accept(hq_pos(h))).then(|| Self {
                    id,
                    clan: owner,
                    at: hq_pos(h),
                })
            })
            .min_by(|a, b| {
                distance(a.at, home)
                    .total_cmp(&distance(b.at, home))
                    .then(a.clan.cmp(&b.clan))
            })
    }

    pub fn raid(
        &self,
        s: &mut WorldState,
        cid: u32,
        home: Point,
        m: &assembly::Member,
        here: Point,
    ) -> Order {
        let p = self.at;
        let d = distance(here, p);
        if d <= 1100. && (d <= 500. || s.geodata.has_line_of_sight(here, p)) {
            return Order::Act(Action::Npc(self.id));
        }
        let (dx, dy) = ((p.0 - home.0) as f64, (p.1 - home.1) as f64);
        let side = if m.party % 2 == 0 { 320. } else { -320. };
        let length = dx.hypot(dy);
        if length > 0. {
            let x = p.0 + (-dy * side / length).round() as i32;
            let y = p.1 + (dx * side / length).round() as i32;
            let at = (x, y, s.geodata.floor_z(x, y, p.2).unwrap_or(p.2));
            if castle::transport::field(cid, at) && s.geodata.can_walk_straight(at, p) {
                return Order::Move(formation(at, m.id, 32));
            }
        }
        Order::Move(formation(p, m.id, 32))
    }
}
