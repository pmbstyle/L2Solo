//! Pure C4 castle siege travel road tables & multi-hop teleport/walk route planner.

use crate::profiles::static_profile;
use crate::profiles_data::Point3;
use crate::travel_data::{CASTLE_ROADS, FLORAN_TO_DION, GLUDIO_ROUTES, GLUDIO_WEST_APPROACH};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct WalkingRoad {
    pub key: String,
    pub waypoints: Vec<Point3>,
    pub length: f64,
}

fn dist3(a: Point3, b: Point3) -> f64 {
    let dx = a.loc_x - b.loc_x;
    let dy = a.loc_y - b.loc_y;
    let dz = a.loc_z - b.loc_z;
    (dx * dx + dy * dy + dz * dz).sqrt()
}

pub fn walking_road(key: String, waypoints: Vec<Point3>) -> WalkingRoad {
    let mut length = 0.0;
    for pair in waypoints.windows(2) {
        length += dist3(pair[0], pair[1]);
    }
    WalkingRoad {
        key,
        waypoints,
        length,
    }
}

pub fn floran_to_dion_road() -> WalkingRoad {
    walking_road("floran_to_dion".to_string(), FLORAN_TO_DION.to_vec())
}

pub fn gludio_roads() -> Vec<WalkingRoad> {
    let gludio_camp = static_profile(1).map(|p| p.camp).unwrap_or(Point3 {
        loc_x: 0.0,
        loc_y: 0.0,
        loc_z: 0.0,
    });
    GLUDIO_ROUTES
        .iter()
        .map(|entry| {
            let mut pts = entry.waypoints.to_vec();
            if matches!(entry.key, "gludin_village" | "abandoned_camp") {
                pts.extend_from_slice(GLUDIO_WEST_APPROACH);
            }
            pts.push(gludio_camp);
            walking_road(entry.key.to_string(), pts)
        })
        .collect()
}

pub fn static_castle_roads(castle_id: u32) -> Vec<WalkingRoad> {
    CASTLE_ROADS
        .iter()
        .find(|t| t.castle_id == castle_id)
        .map(|t| {
            t.roads
                .iter()
                .map(|r| walking_road(r.key.to_string(), r.waypoints.to_vec()))
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
pub struct RoadMetric {
    pub key: String,
    pub first: Point3,
    pub last: Point3,
    pub length: f64,
}

#[derive(Clone, Debug)]
pub struct TeleportHop {
    pub from_town: String,
    pub npc_id: u32,
    pub dest_id: u32,
    pub point: Point3,
    pub price: f64,
    pub dest_town: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RouteChoice {
    pub seconds: f64,
    pub fee: f64,
    pub first_npc_id: Option<u32>,
    pub first_dest_id: Option<u32>,
}

fn landing_road(roads: &[RoadMetric], pt: Point3) -> Option<&RoadMetric> {
    roads.iter().find(|r| dist3(pt, r.first) < 180.0)
}

fn walking_distance(from: Point3, camp: Point3, road: Option<&RoadMetric>) -> f64 {
    let Some(r) = road else {
        return f64::INFINITY;
    };
    dist3(from, r.first) + r.length + dist3(r.last, camp)
}

#[allow(clippy::too_many_arguments)]
pub fn plan_town_route(
    roads: &[RoadMetric],
    edges: &[TeleportHop],
    start: &str,
    from: Point3,
    camp: Point3,
    speed: f64,
    adena: f64,
    by_fare: bool,
) -> Option<RouteChoice> {
    if speed <= 0.0 {
        return None;
    }
    let road_by_key: HashMap<&str, &RoadMetric> =
        roads.iter().map(|r| (r.key.as_str(), r)).collect();

    let direct_road = landing_road(roads, from).or_else(|| road_by_key.get(start).copied());
    let direct_walk = walking_distance(from, camp, direct_road);
    let mut best = if direct_walk.is_finite() {
        Some(RouteChoice {
            seconds: direct_walk / speed,
            fee: 0.0,
            first_npc_id: None,
            first_dest_id: None,
        })
    } else {
        None
    };

    #[derive(Clone)]
    struct QueueItem {
        town: String,
        fee: f64,
        seconds: f64,
        first: Option<(u32, u32)>,
    }

    let cmp_pair = |a_sec: f64, a_fee: f64, b_sec: f64, b_fee: f64| -> std::cmp::Ordering {
        if by_fare {
            a_fee
                .total_cmp(&b_fee)
                .then_with(|| a_sec.total_cmp(&b_sec))
        } else {
            a_sec
                .total_cmp(&b_sec)
                .then_with(|| a_fee.total_cmp(&b_fee))
        }
    };

    let mut queue = vec![QueueItem {
        town: start.to_string(),
        fee: 0.0,
        seconds: 0.0,
        first: None,
    }];
    let mut visited: HashMap<String, Vec<f64>> = HashMap::new();

    while !queue.is_empty() {
        queue.sort_by(|a, b| cmp_pair(a.seconds, a.fee, b.seconds, b.fee));
        let stop = queue.remove(0);
        if let Some(ref b) = best {
            if cmp_pair(stop.seconds, stop.fee, b.seconds, b.fee) != std::cmp::Ordering::Less {
                continue;
            }
        }
        let prev = visited.entry(stop.town.clone()).or_default();
        if prev.iter().any(|&f| f <= stop.fee) {
            continue;
        }
        prev.push(stop.fee);

        for edge in edges.iter().filter(|e| e.from_town == stop.town) {
            let fee = stop.fee + edge.price;
            if fee > adena {
                continue;
            }
            let seconds = stop.seconds + 30.0;
            let first = stop.first.unwrap_or((edge.npc_id, edge.dest_id));
            let dest_road = landing_road(roads, edge.point).or_else(|| {
                edge.dest_town
                    .as_deref()
                    .and_then(|t| road_by_key.get(t).copied())
            });
            let walk_dist = walking_distance(edge.point, camp, dest_road);
            let run = seconds + walk_dist / speed;
            if run.is_finite() {
                let candidate = RouteChoice {
                    seconds: run,
                    fee,
                    first_npc_id: Some(first.0),
                    first_dest_id: Some(first.1),
                };
                if best.as_ref().is_none_or(|b| {
                    cmp_pair(candidate.seconds, candidate.fee, b.seconds, b.fee)
                        == std::cmp::Ordering::Less
                }) {
                    best = Some(candidate);
                }
            }
            if let Some(ref next_town) = edge.dest_town {
                queue.push(QueueItem {
                    town: next_town.clone(),
                    fee,
                    seconds,
                    first: Some(first),
                });
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gludio_and_static_roads_load_with_lengths() {
        let g = gludio_roads();
        assert_eq!(g.len(), 5);
        assert!(g
            .iter()
            .all(|r| r.length > 100.0 && !r.waypoints.is_empty()));
        assert!(!static_castle_roads(2).is_empty());
        assert!(!floran_to_dion_road().waypoints.is_empty());
    }

    #[test]
    fn plan_town_route_uses_teleport_and_respects_adena_budget() {
        let pt = |x, y, z| Point3 {
            loc_x: x,
            loc_y: y,
            loc_z: z,
        };
        let roads = vec![RoadMetric {
            key: "dion_town".to_string(),
            first: pt(1000.0, 0.0, 0.0),
            last: pt(2000.0, 0.0, 0.0),
            length: 1000.0,
        }];
        let edges = vec![TeleportHop {
            from_town: "oren_town".to_string(),
            npc_id: 7177,
            dest_id: 47,
            point: pt(1000.0, 0.0, 0.0),
            price: 5000.0,
            dest_town: Some("dion_town".to_string()),
        }];
        let ok = plan_town_route(
            &roads,
            &edges,
            "oren_town",
            pt(0.0, 0.0, 0.0),
            pt(2000.0, 0.0, 0.0),
            125.0,
            10_000.0,
            false,
        );
        assert_eq!(
            ok,
            Some(RouteChoice {
                seconds: 38.0,
                fee: 5000.0,
                first_npc_id: Some(7177),
                first_dest_id: Some(47),
            })
        );
        // Negative control: insufficient adena blocks teleport
        let blocked = plan_town_route(
            &roads,
            &edges,
            "oren_town",
            pt(0.0, 0.0, 0.0),
            pt(2000.0, 0.0, 0.0),
            125.0,
            1000.0,
            false,
        );
        assert!(blocked.is_none());
    }
}
