//! JS ColdTrip and TripPayment. A route is a quote until departure. Its
//! receipt travels with the actor, including while an AI ticket is in flight.
use super::*;
use l2_bot_travel_core::{
    cold_trip_safety::{ColdTeleportTable, HOP_MS, TOWN_RADIUS, trip_run_ms, trip_town_plan},
    travel_ways::{
        TOWNS, TravelRouteTable, landing_town_idx, town_idx_by_key, travel_routes_between,
    },
};
use std::sync::OnceLock;

// C4 route 462 stops outside. The legacy planning table folds Siff's
// second teleport into it, but visible actors must reach each gatekeeper.
const SIFF: Point = (-113490, 235526, -3646);
const INSIDE: Point = (48736, 248463, -6162);
const TIRAMISA: Point = (49328, 248416, -5952);
const OUTSIDE: Point = (-113329, 235327, -3653);
const RUINS_STOP: Point = (-112367, 234703, -3688);

pub(super) fn in_ruins((x, y, z): Point) -> bool {
    // The same underground region override as travel_ways::get_region_group.
    x >> 15 == 1 && y >> 15 == 7 && z < -3790
}

const CAST: i64 = 20_000;
pub(super) const SCROLL: u32 = 736;

/// Relative times keep both halves of a transfer valid across a clock reset.
/// The final run is stored on the errand. No payment is made on arrival.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct Passage {
    pub gate: Point,
    pub landing: Point,
    pub lead: i64,
    pub transit: i64,
    pub fee: i64,
    pub cast: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next: Option<Connection>,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Connection {
    gate: Point,
    landing: Point,
    transit: i64,
}

impl Passage {
    fn portal(b: &BotState, from: Point, gate: Point, landing: Point) -> Self {
        Self {
            gate,
            landing,
            lead: run(b, from, gate),
            transit: HOP_MS as i64,
            fee: 0,
            cast: false,
            next: None,
        }
    }

    // The fare for the complete itinerary is debited once at departure.
    fn connect(&mut self, second: Self) {
        debug_assert!(!second.cast && second.next.is_none());
        self.fee += second.fee;
        self.next = Some(Connection {
            gate: second.gate,
            landing: second.landing,
            transit: second.transit,
        });
    }

    pub(super) fn onward(self, b: &BotState) -> Option<Self> {
        let next = self.next?;
        Some(Self {
            gate: next.gate,
            landing: next.landing,
            transit: next.transit,
            lead: run(b, self.landing, next.gate),
            fee: 0,
            cast: false,
            next: None,
        })
    }

    pub(super) fn duration(self, b: &BotState, goal: Point) -> i64 {
        let tail = match self.onward(b) {
            Some(p) => p.lead + p.transit + run(b, p.landing, goal).max(1000),
            None => run(b, self.landing, goal).max(1000),
        };
        self.lead.saturating_add(self.transit).saturating_add(tail)
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Route {
    pub via: Option<Passage>,
    pub duration: i64,
}

pub(super) fn run(b: &BotState, from: Point, to: Point) -> i64 {
    let speed = b.profile.as_ref().map_or(120., |p| p.run_speed.max(1.));
    (trip_run_ms(from.0 as f64, from.1 as f64, to.0 as f64, to.1 as f64) * 120. / speed).ceil()
        as i64
}

fn field_landing(x: f64, y: f64, z: f64) -> Point {
    match (x as i32, y as i32, z as i32) {
        (49315, 248452, -5960) => RUINS_STOP,
        point => point,
    }
}

fn teleports() -> &'static ColdTeleportTable {
    static TABLE: OnceLock<ColdTeleportTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let points = TravelRouteTable::global().teleport_points();
        let towns: Vec<_> = TOWNS.iter().map(|t| t.key.to_owned()).collect();
        let mut coords = Vec::with_capacity(points.len() * 2);
        let mut edges = Vec::new();
        for (i, p) in points.iter().enumerate() {
            let (x, y, _) = field_landing(p.loc_x, p.loc_y, p.loc_z);
            coords.extend([f64::from(x), f64::from(y)]);
            for &(town, hops) in &p.hops {
                if let Some(idx) = town_idx_by_key(town) {
                    edges.extend([idx as i32, i as i32, hops as i32]);
                }
            }
        }
        ColdTeleportTable::new(&coords, &towns, &edges).expect("static C4 travel routes")
    })
}

impl Route {
    pub(super) fn walk(b: &BotState, from: Point, to: Point) -> Self {
        Self {
            via: None,
            duration: run(b, from, to).max(1000),
        }
    }

    pub fn fee(self) -> i64 {
        self.via.map_or(0, |v| v.fee)
    }

    pub fn scroll(self) -> bool {
        self.via.is_some_and(|v| v.cast)
    }

    pub fn town(b: &BotState, from: Point, to: Point, has_scroll: bool) -> Option<Self> {
        if in_ruins(from) && !in_ruins(to) && !has_scroll {
            if l2_world_data::restart::closes_towns(b.karma) {
                return None;
            }
            let mut via = Passage::portal(b, from, TIRAMISA, OUTSIDE);
            if let Some(next) = Self::town(b, OUTSIDE, to, false)?.via {
                via.connect(next);
            }
            return Some(Self {
                duration: via.duration(b, to),
                via: Some(via),
            });
        }
        let (x, y, z) = (from.0 as f64, from.1 as f64, from.2 as f64);
        let path = travel_routes_between(x, y, z, to.0 as f64, to.1 as f64, to.2 as f64);
        let start = &TOWNS[town_idx_by_key(path.start_key)?];
        let end = &TOWNS[town_idx_by_key(path.gate_key)?];
        let route = TravelRouteTable::global().route(start.key, end.key);
        let plan = trip_town_plan(
            x,
            y,
            to.0 as f64,
            to.1 as f64,
            true,
            start.loc_x,
            start.loc_y,
            true,
            start.key == path.destination_key,
            path.destination_key == "floran_village",
            end.loc_x,
            end.loc_y,
            route.is_some(),
            route.map_or(0., |r| r.hops as f64),
            l2_world_data::restart::closes_towns(b.karma),
            has_scroll,
            CAST as f64,
        )?;
        if plan.karma_walk || plan.here {
            return Some(Self::walk(b, from, to));
        }
        let r = route?;
        // No reason to visit a gatekeeper in the same region when walking.
        if r.hops == 0 && !plan.scroll {
            return Some(Self::walk(b, from, to));
        }
        let gate = (start.loc_x as i32, start.loc_y as i32, start.loc_z as i32);
        let landing = (end.loc_x as i32, end.loc_y as i32, end.loc_z as i32);
        let lead = if plan.scroll {
            CAST
        } else {
            run(b, from, gate)
        };
        let transit = r.hops as i64 * HOP_MS as i64;
        Some(Self {
            via: Some(Passage {
                gate,
                landing,
                lead,
                transit,
                fee: r.fee.into(),
                cast: plan.scroll,
                next: None,
            }),
            duration: lead + transit + run(b, landing, to).max(1000),
        })
    }

    /// A failed field walk can strand a hunter outside the navigable area.
    /// Use the normal recall delay and walk from the village after landing.
    pub(super) fn recall_field(b: &BotState, town: Point, to: Point) -> Self {
        Self {
            via: Some(Passage {
                gate: town,
                landing: town,
                lead: CAST,
                transit: 0,
                fee: 0,
                cast: true,
                next: None,
            }),
            duration: CAST + run(b, town, to).max(1000),
        }
    }

    /// Travel to a hunting ground is free in JS. The same lead time applies
    /// to a cold recall. Near a town, walk to the gate before the first hop.
    pub fn field(b: &BotState, from: Point, to: Point) -> Self {
        if in_ruins(to) && !l2_world_data::restart::closes_towns(b.karma) {
            if in_ruins(from) {
                return Self::walk(b, from, to);
            }
            let via = match Self::field_leg(b, from, SIFF).via {
                Some(mut first) => {
                    first.connect(Passage::portal(b, first.landing, SIFF, INSIDE));
                    first
                }
                None => Passage::portal(b, from, SIFF, INSIDE),
            };
            return Self {
                duration: via.duration(b, to),
                via: Some(via),
            };
        }
        let route = Self::field_leg(b, from, to);
        if route.via.is_none()
            && in_ruins(from)
            && !in_ruins(to)
            && !l2_world_data::restart::closes_towns(b.karma)
        {
            let via = Passage::portal(b, from, TIRAMISA, OUTSIDE);
            return Self {
                via: Some(via),
                duration: via.duration(b, to),
            };
        }
        route
    }

    fn field_leg(b: &BotState, from: Point, to: Point) -> Self {
        let walk = Self::walk(b, from, to);
        if walk.duration <= HOP_MS as i64 || l2_world_data::restart::closes_towns(b.karma) {
            return walk;
        }
        let (x, y, z) = (from.0 as f64, from.1 as f64, from.2 as f64);
        let town = &TOWNS[landing_town_idx(x, y, z)];
        let choice = teleports().spot_plan(
            x,
            y,
            to.0 as f64,
            to.1 as f64,
            false,
            town.loc_x,
            town.loc_y,
            Some(town.key),
            CAST as f64,
        );
        let Some(p) = TravelRouteTable::global()
            .teleport_points()
            .get(choice.teleport_index as usize)
        else {
            return walk;
        };
        let gate = (town.loc_x as i32, town.loc_y as i32, town.loc_z as i32);
        let landing = field_landing(p.loc_x, p.loc_y, p.loc_z);
        let cast = (x - town.loc_x).hypot(y - town.loc_y) > TOWN_RADIUS;
        let base = if cast {
            CAST
        } else {
            trip_run_ms(x, y, town.loc_x, town.loc_y) as i64
        };
        let lead = if cast { CAST } else { run(b, from, gate) };
        let transit = (choice.start_ms as i64 - base).max(0);
        let duration = lead + transit + run(b, landing, to).max(1000);
        if duration >= walk.duration {
            return walk;
        }
        Self {
            via: Some(Passage {
                gate,
                landing,
                lead,
                transit,
                fee: 0,
                cast,
                next: None,
            }),
            duration,
        }
    }
}
