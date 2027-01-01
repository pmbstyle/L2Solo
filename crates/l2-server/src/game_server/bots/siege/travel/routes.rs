//! Road metrics and gatekeeper edges are shared by the whole army. A
//! fighter carries only a road index and the next point, even on long roads.
use super::*;

use l2_bot_travel_core::travel_ways::{GATEKEEPER_TOWNS, town_idx_by_key};
use l2_siege_core::profiles_data::Point3;
use l2_siege_core::travel::{self, RoadMetric, TeleportHop, WalkingRoad};

fn pt(p: Point) -> Point3 {
    Point3 {
        loc_x: p.0 as f64,
        loc_y: p.1 as f64,
        loc_z: p.2 as f64,
    }
}

pub(super) struct Map {
    pub roads: Vec<WalkingRoad>,
    metrics: Vec<RoadMetric>,
    pub(super) edges: Vec<TeleportHop>,
    closed: u16,
    pub camp: Point,
    pub cid: u32,
}

fn closures(s: &WorldState, cid: u32) -> u16 {
    s.sim
        .sieges
        .iter()
        .filter(|c| c.active && c.id <= 7)
        .fold(1 << cid, |acc, c| acc | (1 << c.id))
}

impl Map {
    pub fn new(route: &Campaign) -> Self {
        let cid = route.id;
        let mut roads = if cid == 1 {
            travel::gludio_roads()
        } else {
            travel::static_castle_roads(cid)
        };
        if let Some(town) = transport::town(cid)
            && !roads.iter().any(|r| r.key == town)
            && let Some(t) = town_idx_by_key(town)
        {
            let waypoints = std::iter::once(pt(city(t)))
                .chain(route.town_waypoints.iter().copied())
                .chain(std::iter::once(route.camp))
                .collect();
            roads.push(travel::walking_road(town.to_owned(), waypoints));
        }
        roads.retain(|r| !r.waypoints.is_empty());
        let metrics = roads
            .iter()
            .map(|r| RoadMetric {
                key: r.key.clone(),
                first: r.waypoints[0],
                last: *r.waypoints.last().expect("route has at least one waypoint"),
                length: r.length,
            })
            .collect();
        // Floran has no gate. Walk this road first, then replan from Dion.
        if !roads.iter().any(|r| r.key == "floran_village") {
            roads.push(travel::floran_to_dion_road())
        }
        Self {
            roads,
            metrics,
            edges: Vec::new(),
            closed: 0,
            cid,
            camp: pos(route.camp),
        }
    }

    pub fn refresh(&mut self, s: &WorldState) {
        let mask = closures(s, self.cid);
        if self.closed == mask {
            return;
        }
        self.closed = mask;
        self.edges.clear();
        for &(npc, source) in GATEKEEPER_TOWNS {
            let catalog = &s.sim.living.teleports;
            let Some(gate) = catalog.town_gatekeeper(npc) else { continue };
            for dest in gate.destinations.iter().map(|row| row.id) {
                let Some(d) = gatekeeper_destination(catalog, npc, dest) else { continue };
                if transport::blocked(s, npc, d, Some(self.cid)) {
                    continue;
                }
                let p = (d.loc_x, d.loc_y, d.loc_z);
                let town = (0..TOWNS.len()).find(|&i| distance(p, city(i)) < 1800.);
                self.edges.push(TeleportHop {
                    from_town: source.to_owned(),
                    npc_id: npc,
                    dest_id: dest,
                    point: pt(p),
                    price: d.price as f64,
                    dest_town: town.map(|i| TOWNS[i].key.to_owned()),
                });
            }
        }
    }

    pub fn from_town(&self, town: usize, here: Point, b: &BotState) -> Option<Step> {
        let key = TOWNS[town].key;
        let plan = travel::plan_town_route(
            &self.metrics,
            &self.edges,
            key,
            pt(here),
            pt(self.camp),
            b.profile.as_ref().map_or(120., |p| p.run_speed.max(1.)),
            b.adena as f64,
            false,
        );
        if let Some((npc, dest)) = plan.and_then(|p| p.first_npc_id.zip(p.first_dest_id)) {
            return Some(Step::Gate(npc, dest));
        }
        self.landing(here).or_else(|| {
            self.roads
                .iter()
                .position(|r| {
                    r.key == key || (key == "floran_village" && r.key == "floran_to_dion")
                })
                .map(|r| Step::Road(r, 0))
        })
    }

    pub fn landing(&self, here: Point) -> Option<Step> {
        self.roads
            .iter()
            .position(|r| distance(pos(r.waypoints[0]), here) < 180.)
            .map(|r| Step::Road(r, 0))
    }

    pub fn resume(&self, s: &mut WorldState, p: Point) -> Option<Step> {
        for (r, road) in self.roads.iter().enumerate() {
            for (i, pair) in road.waypoints.windows(2).enumerate() {
                let (a, b) = (pair[0], pair[1]);
                let (dx, dy) = (b.loc_x - a.loc_x, b.loc_y - a.loc_y);
                let (x, y) = (p.0 as f64 - a.loc_x, p.1 as f64 - a.loc_y);
                let t = (x * dx + y * dy) / (dx * dx + dy * dy);
                if (0.0..=1.).contains(&t)
                    && (x - dx * t).hypot(y - dy * t) <= 48.
                    && s.geodata.can_walk_straight(p, pos(b))
                {
                    return Some(Step::Road(r, i + 1));
                }
            }
        }
        None
    }
}
