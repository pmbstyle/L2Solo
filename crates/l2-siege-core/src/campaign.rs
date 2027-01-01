//! Resolve the typed C4 profiles once. The four standard castles share Gludio's
//! geometry, but use their own outer gate as origin and their own door IDs.
//! Heights here are floor hints. The server resolves steps against live geodata.

use std::sync::OnceLock;

use crate::catalog_data::{CASTLE_DEFS, CatalogDoorDef, GLUDIO_DEF, PosHead, SIEGE_NPC_TEMPLATES};
use crate::profiles::{standard_layout, static_profile, transform_bounds, transform_point};
use crate::profiles_data::{GateRouteDef, Point3, TowerDef, ZoneDef};
use crate::readiness::{
    DION_STRENGTH, GLUDIO_STRENGTH, GuardSpawn, ReadinessApproach, RoutePressure,
    required_strength_from_pressure, route_pressure,
};
use crate::rules::ZoneArea;

#[derive(Debug)]
pub struct Campaign {
    pub id: u32,
    pub camp: Point3,
    pub heading: i32,
    pub min_engineers: usize,
    pub town_waypoints: &'static [Point3],
    pub rear_exit: Vec<Point3>,
    pub approaches: Vec<Gate>,
    pub steps: Vec<Objective>,
    /// Remaining life crystals outside the main assault route.
    pub crystals: Vec<Crystal>,
    guards: &'static [[i64; 7]],
    pub readiness: Vec<ReadinessApproach>,
    pub door_hps: Vec<(i32, f64)>,
}

#[derive(Debug)]
pub struct Crystal {
    pub id: u32,
    pub point: Point3,
    pub chamber: Option<u32>,
}

#[derive(Debug)]
pub struct Gate {
    pub door: u32,
    pub outside: Point3,
    pub inside: Option<Point3>,
    pub golem: bool,
    pub bridge_entry: Option<Point3>,
    pub golem_deploy: Option<Point3>,
    pub strike: Option<Point3>,
    pub defense_point: Option<Point3>,
    pub firing_points: Vec<Point3>,
    pub counterfire: Vec<Point3>,
    pub via: Vec<Point3>,
    pub defenses: Vec<Defense>,
}

#[derive(Debug)]
pub struct Defense {
    pub bounds: [f64; 6],
    pub point: Point3,
    pub muster: Point3,
    pub rally: Point3,
    pub flanks: Vec<Point3>,
}

#[derive(Debug)]
pub enum Objective {
    Clear {
        zone: ZoneDef,
        entry: Option<Point3>,
        artifact: Option<u32>,
    },
    Breach(Gate),
    Tower(TowerDef),
    Seal {
        artifact: u32,
        anchor: Point3,
        point: Point3,
        entrances: Vec<Point3>,
        teleport_approach: Option<Point3>,
    },
}

pub fn campaign(id: u32) -> Option<&'static Campaign> {
    static ALL: OnceLock<Vec<Campaign>> = OnceLock::new();
    ALL.get_or_init(|| {
        std::iter::once(GLUDIO_DEF.id)
            .chain(CASTLE_DEFS.iter().map(|c| c.id))
            .filter_map(resolve)
            .collect()
    })
    .iter()
    .find(|p| p.id == id)
}

/// Guard levels are owned by the loaded NPC pack for castles 1–5, and by the
/// supplemental siege catalog for Innadril and Goddard. Resolve once per world.
pub fn strength_requirements(level: impl Fn(u32) -> Option<i32>) -> [f64; 8] {
    let mut result = [f64::INFINITY; 8];
    result[1] = GLUDIO_STRENGTH;
    result[2] = DION_STRENGTH;
    let Some(reference) = campaign(2).and_then(|p| pressure(p, &level)) else {
        return result;
    };
    for (id, required) in result.iter_mut().enumerate().skip(3) {
        if let Some(p) = campaign(id as u32).and_then(|p| pressure(p, &level)) {
            *required = required_strength_from_pressure(p, reference);
        }
    }
    result
}
fn origin(p: PosHead) -> Point3 {
    Point3 {
        loc_x: p.loc_x,
        loc_y: p.loc_y,
        loc_z: p.loc_z,
    }
}

fn resolve(id: u32) -> Option<Campaign> {
    let castle = CASTLE_DEFS.iter().find(|c| c.id == id);
    let (doors, guards, artifact) = match castle {
        Some(c) => (c.doors, c.guards, c.artifacts.first()?.npc_id),
        None if id == GLUDIO_DEF.id => (
            GLUDIO_DEF.doors,
            GLUDIO_DEF.guards,
            GLUDIO_DEF.artifact.npc_id,
        ),
        _ => return None,
    };
    let layout = standard_layout(id as i32);
    let profile = static_profile(if layout.is_some() { 1 } else { id as i32 })?;
    let source = origin(GLUDIO_DEF.doors[0].position);
    let front = doors.iter().find(|g| g.group == "outer")?;
    let target = origin(front.position);
    let map = |p| layout.map_or(p, |l| transform_point(p, source, target, l.rotation));
    let bounds = |a| layout.map_or(a, |l| transform_bounds(a, source, target, l.rotation));
    let points = |list: &[Point3]| list.iter().copied().map(map).collect::<Vec<_>>();
    let door_for = |route: &GateRouteDef| -> Option<&CatalogDoorDef> {
        if layout.is_none() {
            return doors.iter().find(|d| d.id == route.door as u32);
        }
        let original = GLUDIO_DEF
            .doors
            .iter()
            .find(|d| d.id == route.door as u32)?;
        let slot = GLUDIO_DEF
            .doors
            .iter()
            .filter(|d| d.group == original.group)
            .position(|d| d.id == original.id)?;
        doors.iter().filter(|d| d.group == original.group).nth(slot)
    };
    let gate = |g: &GateRouteDef| -> Option<Gate> {
        Some(Gate {
            door: door_for(g)?.id,
            outside: map(g.outside),
            inside: g.inside.map(map),
            golem: g.golem,
            bridge_entry: g.bridge_entry.map(map),
            golem_deploy: g.golem_deploy.map(map),
            strike: g.strike.map(map),
            defense_point: g.defense_point.map(map),
            firing_points: points(g.firing_points),
            counterfire: points(g.counterfire),
            via: points(g.via),
            defenses: g
                .defenses
                .iter()
                .map(|d| Defense {
                    bounds: bounds(d.bounds),
                    point: map(d.point),
                    muster: map(d.muster),
                    rally: map(d.rally),
                    flanks: points(d.flanks),
                })
                .collect(),
        })
    };
    let approaches: Vec<_> = profile.approaches.iter().map(gate).collect::<Option<_>>()?;
    let mut steps = Vec::new();
    for s in profile.steps {
        let objective = if let Some(g) = s.gate.as_ref() {
            Objective::Breach(gate(g)?)
        } else if let Some(t) = s.tower {
            Objective::Tower(TowerDef {
                id: t.id,
                point: map(t.point),
            })
        } else if let Some(z) = s.zone {
            Objective::Clear {
                zone: ZoneDef {
                    point: map(z.point),
                    bounds: bounds(z.bounds),
                },
                entry: s.entry.map(map),
                artifact: s.artifact.map(|a| a as u32),
            }
        } else {
            Objective::Seal {
                artifact: s.artifact.map_or(artifact, |a| a as u32),
                anchor: map(s.anchor?),
                point: map(s.seal?),
                entrances: points(s.entrances),
                teleport_approach: s.teleport_approach.map(map),
            }
        };
        steps.push(objective);
    }
    let readiness = approaches
        .iter()
        .map(|a| ReadinessApproach {
            door_id: a.door as i32,
            is_golem: a.golem,
            step_doors: steps
                .iter()
                .filter_map(|s| match s {
                    Objective::Breach(g) => Some((g.door as i32, g.golem)),
                    _ => None,
                })
                .collect(),
            seal_count: steps
                .iter()
                .filter(|s| matches!(s, Objective::Seal { .. }))
                .count(),
        })
        .collect();
    let crystals = castle
        .map_or(GLUDIO_DEF.towers, |c| c.towers)
        .iter()
        .filter(|t| {
            t.npc_id == 12314
                && !steps
                    .iter()
                    .any(|step| matches!(step,Objective::Tower(key) if key.id as u32==t.id))
        })
        .map(|t| Crystal {
            id: t.id,
            point: origin(t.position),
            chamber: profile
                .crystal_rooms
                .iter()
                .find(|r| r.key as u32 == t.id)
                .map(|r| r.door as u32),
        })
        .collect();
    let plan = Campaign {
        id,
        crystals,
        camp: map(profile.camp),
        heading: (profile.heading + layout.map_or(0, |l| l.rotation)) % 65536,
        min_engineers: profile.min_engineers.unwrap_or(0) as usize,
        town_waypoints: layout.map_or(profile.town_waypoints, |l| l.town_waypoints),
        rear_exit: points(profile.rear_exit),
        approaches,
        steps,
        guards,
        readiness,
        door_hps: doors.iter().map(|d| (d.id as i32, d.hp as f64)).collect(),
    };
    Some(plan)
}

fn pressure(plan: &Campaign, level: &impl Fn(u32) -> Option<i32>) -> Option<RoutePressure> {
    let a = plan.approaches.first()?;
    let mut pts = a.via.clone();
    pts.extend(a.bridge_entry);
    pts.extend(a.golem_deploy);
    pts.extend(a.firing_points.iter().copied());
    let mut posts = Vec::new();
    let mut post = |bounds| {
        posts.push(vec![ZoneArea {
            bounds,
            points: Vec::new(),
        }])
    };
    for g in std::iter::once(a).chain(plan.steps.iter().filter_map(|s| {
        if let Objective::Breach(g) = s {
            Some(g)
        } else {
            None
        }
    })) {
        pts.push(g.outside);
        pts.extend(g.strike);
        pts.extend(g.inside);
        for d in &g.defenses {
            post(d.bounds)
        }
    }
    for step in &plan.steps {
        match step {
            Objective::Clear { zone, entry, .. } => {
                pts.extend(*entry);
                pts.push(zone.point);
                post(zone.bounds)
            }
            Objective::Tower(t) => pts.push(t.point),
            Objective::Seal { anchor, point, .. } => pts.extend([*anchor, *point]),
            Objective::Breach(_) => {}
        }
    }
    let guards: Vec<_> = plan
        .guards
        .iter()
        .map(|&[_, npc, x, y, z, _, _]| GuardSpawn {
            point: Point3 {
                loc_x: x as f64,
                loc_y: y as f64,
                loc_z: z as f64,
            },
            level: SIEGE_NPC_TEMPLATES
                .iter()
                .find(|n| n.self_id == npc as u32)
                .map(|n| n.level)
                .or_else(|| level(npc as u32))
                .unwrap_or(56) as f64,
        })
        .collect();
    Some(route_pressure(&pts, &posts, &guards))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_routes_match_js_gate_transforms_pressure_and_seal_targets() {
        // BotSiegeProfiles.profileFor + BotSiegeReadiness.requiredStrength
        // on raw floor hints, prior to the live geodata snap.
        // Base pack guards from DataCache.npcRow. The source provides
        // every rank for three standard castles and the stronger Aden ranks.
        let strengths = strength_requirements(|id| {
            Some(match id {
                12093 | 12124 | 12212 => 65,
                12094 | 12125 | 12213 => 62,
                12095 | 12108 | 12126 | 12139 | 12214 | 12227 => 60,
                12096..=12098
                | 12109..=12111
                | 12127..=12129
                | 12140..=12142
                | 12215..=12217
                | 12228..=12230 => 58,
                12254 => 75,
                12278 => 70,
                12279..=12281 => 68,
                12269 | 12270 | 12282..=12284 => 66,
                _ => 56,
            })
        });
        let expected = [
            (1, -16240, 116360, 20.25, -18108, 108068),
            (2, 20200, 153389, 27., 22068, 161681),
            (3, 109562, 146970, 27., 117854, 145102),
            (4, 75630, 39064, 27., 83922, 37196),
            (5, 148470, 10904, 35.81734317343175, 147463, 1625),
            (6, 114151, 242168, 27., 116019, 250460),
            (7, 148656, -43148, 36.44, 148353, -50361),
        ];
        for (id, x, y, strength, sx, sy) in expected {
            let p = campaign(id).unwrap_or_else(|| panic!("no campaign for castle {id}"));
            assert_eq!((p.camp.loc_x as i32, p.camp.loc_y as i32), (x, y));
            let seals: Vec<_> = p
                .steps
                .iter()
                .filter_map(|s| match s {
                    Objective::Seal {
                        point, artifact, ..
                    } => Some(((point.loc_x as i32, point.loc_y as i32), *artifact)),
                    _ => None,
                })
                .collect();
            assert_eq!(seals[0].0, (sx, sy));
            assert_eq!(seals.len(), if id == 7 { 2 } else { 1 });
            if id == 7 {
                assert_eq!(seals[0].1, 12832);
                assert_eq!(seals[1], ((146601, -50345), 12831));
            }
            assert_eq!(p.crystals.len(), if matches!(id, 5 | 7) { 2 } else { 1 });
            for crystal in &p.crystals {
                if let Some(door) = crystal.chamber {
                    assert!(p.door_hps.iter().any(|(key, _)| *key == door as i32));
                } else {
                    assert_ne!(id, 7);
                }
            }
            for approach in &p.readiness {
                assert!(
                    p.door_hps
                        .iter()
                        .any(|&(door, hp)| door == approach.door_id && hp > 0.)
                );
                for &(gate, _) in &approach.step_doors {
                    assert!(p.door_hps.iter().any(|&(door, hp)| door == gate && hp > 0.));
                }
            }
            assert_eq!(p.min_engineers, usize::from(id == 5));
            assert!(
                (strengths[id as usize] - strength).abs() < 1e-8,
                "castle {id} required {}",
                strengths[id as usize]
            );
        }
        assert!(campaign(0).is_none());
        assert!(campaign(8).is_none());
    }
}
