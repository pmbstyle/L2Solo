//! Expand a castle profile into one shared route per army. Each fighter
//! advances independently and rechecks real structures before passing a gate.
use super::*;
use l2_siege_core::campaign::{Gate, Objective};
use l2_siege_core::profiles_data::Point3;

#[derive(Clone, Copy, Debug)]
pub(super) enum Leg {
    Move(Point),
    Deploy {
        door: u32,
        pad: Point,
        post: engine::Station,
    },
    Gate {
        outside: Point,
        inside: Option<Point>,
        outer: bool,
        door: u32,
        strike: Point,
        hold: Point,
        engine: bool,
    },
    Pull(&'static l2_siege_core::campaign::Defense),
    Sweep {
        center: Point,
        bounds: [f64; 6],
    },
    Tower {
        key: u32,
        point: Point,
        detail: bool,
        room: Option<u32>,
    },
    Regroup(Point),
    Seal(Hall),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Hall {
    pub npc: u32,
    pub point: Point,
    pub cover: Point,
    pub entrances: &'static [Point3],
    pub teleport: Option<Point>,
    pub zone: Option<(Point, [f64; 6])>,
}

#[derive(Default)]
pub(super) struct Route {
    pub legs: Vec<Leg>,
    pub front: usize,
    pub machine: bool,
}

pub(super) fn pos(p: Point3) -> Point {
    (
        p.loc_x.round() as i32,
        p.loc_y.round() as i32,
        p.loc_z.round() as i32,
    )
}

pub(super) fn door(s: &WorldState, key: u32) -> Option<&castle::CastleDoorState> {
    let runtime = &s.npc_world.siege_runtime;
    runtime.doors.get(runtime.door_by_catalog_id.get(&key)?)
}

pub(super) fn open(s: &WorldState, key: u32) -> bool {
    door(s, key).is_some_and(|d| d.open || d.is_destroyed())
}

pub(super) fn artifact(s: &WorldState, cid: u32, npc: u32) -> Option<&castle::CastleArtifactState> {
    s.npc_world
        .siege_runtime
        .artifacts
        .get(&cid)?
        .iter()
        .find(|a| {
            s.npc_world
                .npcs
                .get(&a.object_id)
                .is_some_and(|n| n.template.self_id == npc)
        })
}
pub(super) fn tower(s: &WorldState, cid: u32, key: u32) -> Option<u32> {
    s.npc_world
        .siege_runtime
        .towers
        .values()
        .find(|t| t.castle_id == cid && t.tower_id == key && t.alive)
        .map(|t| t.object_id)
}

fn gate(legs: &mut Vec<Leg>, g: &'static Gate, outer: bool, machine: bool) {
    legs.extend(g.via.iter().copied().map(|p| Leg::Move(pos(p))));
    let strike = pos(g.strike.unwrap_or(g.outside));
    if outer
        && machine
        && let Some(p) = g.golem_deploy
    {
        legs.push(Leg::Deploy {
            door: g.door,
            pad: pos(p),
            post: engine::Station {
                strike,
                bridge: g.bridge_entry.map(pos),
            },
        });
    }
    if let Some(p) = g.bridge_entry {
        legs.push(Leg::Move(pos(p)))
    }
    for d in &g.defenses {
        if g.bridge_entry.is_none() {
            legs.push(Leg::Move(pos(d.muster)))
        }
        legs.push(Leg::Pull(d));
        legs.push(Leg::Move(pos(d.rally)));
    }
    legs.push(Leg::Move(pos(g.outside)));
    legs.push(Leg::Gate {
        outside: pos(g.outside),
        inside: g.inside.map(pos),
        door: g.door,
        outer,
        strike,
        hold: pos(g.firing_points.first().copied().unwrap_or(g.outside)),
        engine: machine,
    });
    if let Some(inside) = g.inside {
        legs.push(Leg::Move(pos(inside)))
    }
}

pub(super) fn seal_approach(castle_id: u32, artifact: u32, point: Point3) -> Point {
    // C4 starts the seal at 85 units. Keep the approach on the
    // room side, even for profiles aimed at the old landing radius.
    let mut approach = pos(point);
    if let Some(def) = castle::castle_artifacts_def(castle_id)
        .iter().find(|d| d.npc_id == artifact)
    {
        let p = def.position;
        let dx = approach.0 as f64 - p.loc_x;
        let dy = approach.1 as f64 - p.loc_y;
        let scale = 60.0 / dx.hypot(dy).max(60.0);
        approach = (
            (p.loc_x + scale * dx).round() as i32,
            (p.loc_y + scale * dy).round() as i32,
            p.loc_z.round() as i32,
        );
    }
    approach
}

impl Route {
    pub fn build(plan: &'static Campaign, front: usize, machine: bool) -> Self {
        let mut legs = Vec::new();
        let entry_gate = &plan.approaches[front];
        gate(&mut legs, entry_gate, true, machine);
        for (i, step) in plan.steps.iter().enumerate() {
            if matches!(step, Objective::Clear { .. })
                && let Some(Objective::Seal { anchor, .. }) = plan.steps.get(i + 1)
            {
                for t in &plan.crystals {
                    legs.push(Leg::Tower {
                        key: t.id,
                        point: pos(t.point),
                        detail: true,
                        room: t.chamber,
                    });
                }
                // The detour ends at the hall entrance. Pursuing a guard
                // from the other side of the wall can never clear this room.
                legs.push(Leg::Regroup(pos(*anchor)));
                continue;
            }
            match step {
                Objective::Clear { zone, .. } => {
                    legs.push(Leg::Sweep {
                        center: pos(zone.point),
                        bounds: zone.bounds,
                    });
                    legs.push(Leg::Move(pos(zone.point)));
                }
                Objective::Breach(g) => gate(&mut legs, g, false, g.golem),
                Objective::Tower(t) => legs.push(Leg::Tower {
                    key: t.id as u32,
                    detail: false,
                    room: None,
                    point: pos(t.point),
                }),
                Objective::Seal {
                    anchor,
                    point,
                    artifact,
                    entrances,
                    teleport_approach,
                } => {
                    let zone = match i.checked_sub(1).and_then(|i| plan.steps.get(i)) {
                        Some(Objective::Clear { zone, .. }) => Some((pos(zone.point), zone.bounds)),
                        _ => {
                            legs.push(Leg::Regroup(pos(*anchor)));
                            None
                        }
                    };
                    let approach = seal_approach(plan.id, *artifact, *point);
                    legs.push(Leg::Seal(Hall {
                        npc: *artifact,
                        point: approach,
                        cover: pos(*anchor),
                        entrances,
                        teleport: teleport_approach.map(pos),
                        zone,
                    }));
                }
            }
        }
        Self {
            legs,
            front,
            machine,
        }
    }
}

pub(super) fn hand(b: &BotState) -> bool {
    !l2_bot_ops_core::bot_roles::is_ranged_role(&b.role)
        && !l2_bot_ops_core::bot_roles::uses_caster_weapon_combat(&roster::role(b))
}

/// A reinforcement may pursue a defender through an already breached gate
/// while its itinerary still points at the rally on the far side. Resume at
/// the courtyard instead of ordering it back through a different leaf.
pub(super) fn passed(s: &WorldState, legs: &[Leg], progress: usize, here: Point) -> Option<usize> {
    for (index, leg) in legs.iter().enumerate().skip(progress) {
        match *leg {
            Leg::Gate {
                door: key,
                outside,
                inside: Some(inside),
                ..
            } => {
                let d = door(s, key)?;
                if !(d.open || d.is_destroyed()) || here.2.abs_diff(inside.2) > 256 {
                    return None;
                }
                let dx = f64::from(inside.0 - outside.0);
                let dy = f64::from(inside.1 - outside.1);
                let length = dx.hypot(dy);
                let x = here.0 as f64 - d.x;
                let y = here.1 as f64 - d.y;
                if length < 1.
                    || x * dx + y * dy < 16. * length
                    || (x * dy - y * dx).abs() > 700. * length
                {
                    return None;
                }
                let advance = (f64::from(inside.0 - here.0) * dx
                    + f64::from(inside.1 - here.1) * dy)
                    / length;
                return Some(index + 1 + usize::from(advance <= 96.));
            }
            Leg::Move(_) | Leg::Pull(_) | Leg::Sweep { .. } | Leg::Deploy { .. } => continue,
            _ => break,
        }
    }
    None
}
