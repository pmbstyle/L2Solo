//! Thin, typed, worker-safe Node-API bridge exposing `crates/l2-siege-core` to Node.js.
//! Zero global mutable state, `#![forbid(unsafe_code)]`, zero JSON serialization.

use l2_siege_core::attack_plan::{
    camp_guard, form_party_plan, select_approach, ApproachCandidate, BotRoleKind, PlanMember,
};
use l2_siege_core::catalog_data::{
    CatalogDoorDef, GludioSiegeDef, PosHead, ZoneAreaDef, CASTLE_DEFS, GLUDIO_DEF, GUARD_SKILLS,
    SIEGE_NPC_TEMPLATES,
};
use l2_siege_core::manor::{harvest_items, seed_by_id};
use l2_siege_core::manor_data::MANOR_SEEDS;
use l2_siege_core::travel::{
    floran_to_dion_road, gludio_roads, plan_town_route, static_castle_roads, RoadMetric,
    TeleportHop,
};
use l2_siege_core::profiles::{standard_layout, static_profile};
use l2_siege_core::profiles_data::{
    CrystalRoomDef, DefenseZoneDef, GateRouteDef, Point3, SiegeStepDef, TowerDef, ZoneDef,
};
use l2_siege_core::readiness::{
    member_strength, plan_roster, route_pressure, EquippedGearSlot, GuardSpawn, PlanRosterInput,
    ReadinessApproach, ReadinessMember,
};
use l2_siege_core::rules::ZoneArea;
use napi::bindgen_prelude::{Error, Result, Status};
use napi_derive::napi;

#[napi(object)]
#[derive(Clone, Copy)]
pub struct Point3Js {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

impl From<Point3Js> for Point3 {
    fn from(p: Point3Js) -> Self {
        Point3 {
            loc_x: p.loc_x,
            loc_y: p.loc_y,
            loc_z: p.loc_z,
        }
    }
}

impl From<Point3> for Point3Js {
    fn from(p: Point3) -> Self {
        Point3Js {
            loc_x: p.loc_x,
            loc_y: p.loc_y,
            loc_z: p.loc_z,
        }
    }
}

#[napi(object)]
#[derive(Clone)]
pub struct ZoneAreaJs {
    pub bounds: Vec<f64>,
    pub points: Option<Vec<Vec<f64>>>,
}

fn to_bounds6(bounds: &[f64]) -> Result<[f64; 6]> {
    if bounds.len() != 6 {
        return Err(Error::new(Status::InvalidArg, "bounds must have 6 elements"));
    }
    Ok([
        bounds[0], bounds[1], bounds[2], bounds[3], bounds[4], bounds[5],
    ])
}

fn to_zone_area(area: ZoneAreaJs) -> Result<ZoneArea> {
    let bounds = to_bounds6(&area.bounds)?;
    let mut points = Vec::new();
    if let Some(pts) = area.points {
        for p in pts {
            if p.len() < 2 {
                return Err(Error::new(Status::InvalidArg, "zone point must have >= 2 coords"));
            }
            points.push([p[0], p[1]]);
        }
    }
    Ok(ZoneArea { bounds, points })
}

#[napi(object)]
pub struct ZoneDefJs {
    pub point: Point3Js,
    pub bounds: Vec<f64>,
}

fn map_zone(z: &ZoneDef) -> ZoneDefJs {
    ZoneDefJs {
        point: z.point.into(),
        bounds: z.bounds.to_vec(),
    }
}

#[napi(object)]
pub struct DefenseZoneDefJs {
    pub point: Point3Js,
    pub bounds: Vec<f64>,
    pub muster: Point3Js,
    pub rally: Point3Js,
    pub flanks: Option<Vec<Point3Js>>,
}

fn map_defense(d: &DefenseZoneDef) -> DefenseZoneDefJs {
    DefenseZoneDefJs {
        point: d.point.into(),
        bounds: d.bounds.to_vec(),
        muster: d.muster.into(),
        rally: d.rally.into(),
        flanks: (!d.flanks.is_empty()).then(|| d.flanks.iter().copied().map(Into::into).collect()),
    }
}

#[napi(object)]
pub struct TowerDefJs {
    pub id: i32,
    pub point: Point3Js,
}

fn map_tower(t: &TowerDef) -> TowerDefJs {
    TowerDefJs {
        id: t.id,
        point: t.point.into(),
    }
}

#[napi(object)]
pub struct CrystalRoomDefJs {
    pub key: i32,
    pub door: i32,
    pub post: Point3Js,
}

fn map_crystal(c: &CrystalRoomDef) -> CrystalRoomDefJs {
    CrystalRoomDefJs {
        key: c.key,
        door: c.door,
        post: c.post.into(),
    }
}

#[napi(object)]
pub struct GateRouteDefJs {
    pub door: i32,
    pub outside: Point3Js,
    pub inside: Option<Point3Js>,
    pub golem: Option<bool>,
    pub bridge_entry: Option<Point3Js>,
    pub golem_deploy: Option<Point3Js>,
    pub strike: Option<Point3Js>,
    pub defense_point: Option<Point3Js>,
    pub firing_points: Option<Vec<Point3Js>>,
    pub counterfire: Option<Vec<Point3Js>>,
    pub via: Option<Vec<Point3Js>>,
    pub bridge_bypass: Option<Vec<ZoneDefJs>>,
    pub defenses: Option<Vec<DefenseZoneDefJs>>,
}

fn map_gate_route(r: &GateRouteDef) -> GateRouteDefJs {
    GateRouteDefJs {
        door: r.door,
        outside: r.outside.into(),
        inside: r.inside.map(Into::into),
        golem: r.golem.then_some(true),
        bridge_entry: r.bridge_entry.map(Into::into),
        golem_deploy: r.golem_deploy.map(Into::into),
        strike: r.strike.map(Into::into),
        defense_point: r.defense_point.map(Into::into),
        firing_points: (!r.firing_points.is_empty())
            .then(|| r.firing_points.iter().copied().map(Into::into).collect()),
        counterfire: (!r.counterfire.is_empty())
            .then(|| r.counterfire.iter().copied().map(Into::into).collect()),
        via: (!r.via.is_empty()).then(|| r.via.iter().copied().map(Into::into).collect()),
        bridge_bypass: (!r.bridge_bypass.is_empty())
            .then(|| r.bridge_bypass.iter().map(map_zone).collect()),
        defenses: (!r.defenses.is_empty())
            .then(|| r.defenses.iter().map(map_defense).collect()),
    }
}

#[napi(object)]
pub struct SiegeStepDefJs {
    pub phase: String,
    pub artifact: Option<i32>,
    pub zone: Option<ZoneDefJs>,
    pub entry: Option<Point3Js>,
    pub tower: Option<TowerDefJs>,
    pub gate: Option<GateRouteDefJs>,
    pub anchor: Option<Point3Js>,
    pub seal: Option<Point3Js>,
    pub entrances: Option<Vec<Point3Js>>,
    pub teleport_approach: Option<Point3Js>,
}

fn map_step(s: &SiegeStepDef) -> SiegeStepDefJs {
    SiegeStepDefJs {
        phase: s.phase.to_string(),
        artifact: s.artifact,
        zone: s.zone.as_ref().map(map_zone),
        entry: s.entry.map(Into::into),
        tower: s.tower.as_ref().map(map_tower),
        gate: s.gate.as_ref().map(map_gate_route),
        anchor: s.anchor.map(Into::into),
        seal: s.seal.map(Into::into),
        entrances: (!s.entrances.is_empty())
            .then(|| s.entrances.iter().copied().map(Into::into).collect()),
        teleport_approach: s.teleport_approach.map(Into::into),
    }
}

#[napi(object)]
pub struct CastleProfileDefJs {
    pub id: i32,
    pub town: String,
    pub heading: i32,
    pub camp: Point3Js,
    pub path_max_nodes: Option<i32>,
    pub min_engineers: Option<i32>,
    pub courtyard: Option<ZoneDefJs>,
    pub outer_tower: Option<TowerDefJs>,
    pub inner_tower: Option<TowerDefJs>,
    pub inner: Option<GateRouteDefJs>,
    pub inner_yard: Option<ZoneDefJs>,
    pub seal_hall: Option<ZoneDefJs>,
    pub hall: Option<Point3Js>,
    pub seal: Option<Point3Js>,
    pub seal_entrances: Option<Vec<Point3Js>>,
    pub teleport_approach: Option<Point3Js>,
    pub rear_exit: Option<Vec<Point3Js>>,
    pub town_waypoints: Option<Vec<Point3Js>>,
    pub crystal_rooms: Option<Vec<CrystalRoomDefJs>>,
    pub approaches: Vec<GateRouteDefJs>,
    pub steps: Vec<SiegeStepDefJs>,
}

#[napi(object)]
pub struct StandardLayoutDefJs {
    pub castle_id: i32,
    pub rotation: i32,
    pub town_waypoints: Option<Vec<Point3Js>>,
    pub bridge_bypass: Option<Vec<ZoneDefJs>>,
}

#[napi]
pub fn siege_static_profile(id: i32) -> Option<CastleProfileDefJs> {
    static_profile(id).map(|p| CastleProfileDefJs {
        id: p.id,
        town: p.town.to_string(),
        heading: p.heading,
        camp: p.camp.into(),
        path_max_nodes: p.path_max_nodes,
        min_engineers: p.min_engineers,
        courtyard: p.courtyard.as_ref().map(map_zone),
        outer_tower: p.outer_tower.as_ref().map(map_tower),
        inner_tower: p.inner_tower.as_ref().map(map_tower),
        inner: p.inner.as_ref().map(map_gate_route),
        inner_yard: p.inner_yard.as_ref().map(map_zone),
        seal_hall: p.seal_hall.as_ref().map(map_zone),
        hall: p.hall.map(Into::into),
        seal: p.seal.map(Into::into),
        seal_entrances: (!p.seal_entrances.is_empty())
            .then(|| p.seal_entrances.iter().copied().map(Into::into).collect()),
        teleport_approach: p.teleport_approach.map(Into::into),
        rear_exit: (!p.rear_exit.is_empty())
            .then(|| p.rear_exit.iter().copied().map(Into::into).collect()),
        town_waypoints: (!p.town_waypoints.is_empty())
            .then(|| p.town_waypoints.iter().copied().map(Into::into).collect()),
        crystal_rooms: (!p.crystal_rooms.is_empty())
            .then(|| p.crystal_rooms.iter().map(map_crystal).collect()),
        approaches: p.approaches.iter().map(map_gate_route).collect(),
        steps: p.steps.iter().map(map_step).collect(),
    })
}

#[napi]
pub fn siege_standard_layout(id: i32) -> Option<StandardLayoutDefJs> {
    standard_layout(id).map(|l| StandardLayoutDefJs {
        castle_id: l.castle_id,
        rotation: l.rotation,
        town_waypoints: (!l.town_waypoints.is_empty())
            .then(|| l.town_waypoints.iter().copied().map(Into::into).collect()),
        bridge_bypass: (!l.bridge_bypass.is_empty())
            .then(|| l.bridge_bypass.iter().map(map_zone).collect()),
    })
}

#[napi(object)]
pub struct PlanMemberJs {
    pub character_id: i32,
    pub level: i32,
    pub is_ranged: bool,
    pub is_tank: bool,
    pub is_healer: bool,
    pub can_buff: bool,
    pub has_recharge: bool,
    pub has_party_buff: bool,
    pub role_kind: String,
}

fn parse_role_kind(role: &str) -> BotRoleKind {
    match role {
        "mage" => BotRoleKind::Mage,
        "archer" => BotRoleKind::Archer,
        _ => BotRoleKind::Other,
    }
}

#[napi(object)]
pub struct PartyPlanJs {
    pub parties: Vec<Vec<i32>>,
    pub overflow: Vec<i32>,
}

#[napi]
pub fn siege_form_party_plan(
    members: Vec<PlanMemberJs>,
    leader_id: i32,
    engineers: Vec<i32>,
    reinforcements: Vec<i32>,
) -> Option<PartyPlanJs> {
    let parsed: Vec<PlanMember> = members
        .into_iter()
        .map(|m| PlanMember {
            character_id: m.character_id,
            level: m.level,
            is_ranged: m.is_ranged,
            is_tank: m.is_tank,
            is_healer: m.is_healer,
            can_buff: m.can_buff,
            has_recharge: m.has_recharge,
            has_party_buff: m.has_party_buff,
            role_kind: parse_role_kind(&m.role_kind),
        })
        .collect();
    form_party_plan(&parsed, leader_id, &engineers, &reinforcements).map(|p| PartyPlanJs {
        parties: p.parties,
        overflow: p.overflow,
    })
}

#[napi]
pub fn siege_camp_guard(
    members: Vec<PlanMemberJs>,
    leader_id: i32,
    engineers: Vec<i32>,
    reinforcements: Vec<i32>,
) -> Vec<i32> {
    let parsed: Vec<PlanMember> = members
        .into_iter()
        .map(|m| PlanMember {
            character_id: m.character_id,
            level: m.level,
            is_ranged: m.is_ranged,
            is_tank: m.is_tank,
            is_healer: m.is_healer,
            can_buff: m.can_buff,
            has_recharge: m.has_recharge,
            has_party_buff: m.has_party_buff,
            role_kind: parse_role_kind(&m.role_kind),
        })
        .collect();
    camp_guard(&parsed, leader_id, &engineers, &reinforcements)
}

#[napi(object)]
pub struct ApproachCandidateJs {
    pub index: u32,
    pub is_golem: bool,
    pub outside: Point3Js,
    pub defenders: u32,
    pub door_hp: f64,
}

#[napi]
pub fn siege_select_approach(
    candidates: Vec<ApproachCandidateJs>,
    has_engineers: bool,
    melee_count: u32,
    camp: Point3Js,
) -> Option<u32> {
    let parsed: Vec<ApproachCandidate> = candidates
        .into_iter()
        .map(|c| ApproachCandidate {
            index: c.index as usize,
            is_golem: c.is_golem,
            outside: c.outside.into(),
            defenders: c.defenders as usize,
            door_hp: c.door_hp,
        })
        .collect();
    select_approach(&parsed, has_engineers, melee_count as usize, camp.into()).map(|i| i as u32)
}

#[napi(object)]
pub struct EquippedGearSlotJs {
    pub slot: i32,
    pub rank: i32,
}

#[napi]
pub fn siege_member_strength(
    level: i32,
    b_rank: i32,
    expertise: i32,
    items: Vec<Vec<EquippedGearSlotJs>>,
) -> f64 {
    let parsed: Vec<Vec<EquippedGearSlot>> = items
        .into_iter()
        .map(|slots| {
            slots
                .into_iter()
                .map(|s| EquippedGearSlot {
                    slot: s.slot,
                    rank: s.rank,
                })
                .collect()
        })
        .collect();
    member_strength(level, b_rank, expertise, &parsed)
}

#[napi(object)]
pub struct GuardSpawnJs {
    pub point: Point3Js,
    pub level: f64,
}

#[napi(object)]
#[derive(Clone, Copy)]
pub struct RoutePressureJs {
    pub total: f64,
    pub peak: f64,
}

#[napi]
pub fn siege_route_pressure(
    points: Vec<Point3Js>,
    posts: Vec<Vec<ZoneAreaJs>>,
    guards: Vec<GuardSpawnJs>,
) -> Result<RoutePressureJs> {
    let pts: Vec<Point3> = points.into_iter().map(Into::into).collect();
    let parsed_posts: Vec<Vec<ZoneArea>> = posts
        .into_iter()
        .map(|areas| areas.into_iter().map(to_zone_area).collect::<Result<Vec<_>>>())
        .collect::<Result<Vec<_>>>()?;
    let parsed_guards: Vec<GuardSpawn> = guards
        .into_iter()
        .map(|g| GuardSpawn {
            point: g.point.into(),
            level: g.level,
        })
        .collect();
    let p = route_pressure(&pts, &parsed_posts, &parsed_guards);
    Ok(RoutePressureJs {
        total: p.total,
        peak: p.peak,
    })
}

#[napi(object)]
pub struct ReadinessMemberJs {
    pub character_id: i32,
    pub level: i32,
    pub strength: f64,
    pub is_ranged: bool,
    pub is_tank: bool,
    pub is_healer: bool,
    pub can_buff: bool,
    pub has_recharge: bool,
    pub has_party_buff: bool,
    pub has_aggression: bool,
    pub can_heal_others: bool,
    pub has_siege_skill: bool,
    pub can_attack_gate_by_hand: bool,
    pub role_kind: String,
}

#[napi(object)]
pub struct ReadinessDoorStepJs {
    pub door_id: i32,
    pub is_golem: bool,
}

#[napi(object)]
pub struct ReadinessApproachJs {
    pub door_id: i32,
    pub is_golem: bool,
    pub step_doors: Vec<ReadinessDoorStepJs>,
    pub seal_count: u32,
}

#[napi(object)]
pub struct DoorHpEntryJs {
    pub door_id: i32,
    pub hp: f64,
}

#[napi(object)]
pub struct PlanRosterInputJs {
    pub members: Vec<ReadinessMemberJs>,
    pub leader_id: i32,
    pub required: f64,
    pub min_engineers: u32,
    pub approaches: Vec<ReadinessApproachJs>,
    pub door_hps: Vec<DoorHpEntryJs>,
    pub seal_seconds: f64,
    pub duration_ms: f64,
}

#[napi(object)]
pub struct RosterPlanJs {
    pub parties: Vec<Vec<i32>>,
    pub engineers: Vec<i32>,
    pub reserve: Vec<i32>,
    pub reinforcements: Vec<i32>,
}

#[napi]
pub fn siege_plan_roster(input: PlanRosterInputJs) -> Option<RosterPlanJs> {
    let members: Vec<ReadinessMember> = input
        .members
        .into_iter()
        .map(|m| ReadinessMember {
            character_id: m.character_id,
            level: m.level,
            strength: m.strength,
            is_ranged: m.is_ranged,
            is_tank: m.is_tank,
            is_healer: m.is_healer,
            can_buff: m.can_buff,
            has_recharge: m.has_recharge,
            has_party_buff: m.has_party_buff,
            has_aggression: m.has_aggression,
            can_heal_others: m.can_heal_others,
            has_siege_skill: m.has_siege_skill,
            can_attack_gate_by_hand: m.can_attack_gate_by_hand,
            role_kind: parse_role_kind(&m.role_kind),
        })
        .collect();
    let approaches: Vec<ReadinessApproach> = input
        .approaches
        .into_iter()
        .map(|a| ReadinessApproach {
            door_id: a.door_id,
            is_golem: a.is_golem,
            step_doors: a
                .step_doors
                .into_iter()
                .map(|d| (d.door_id, d.is_golem))
                .collect(),
            seal_count: a.seal_count as usize,
        })
        .collect();
    let door_hps: Vec<(i32, f64)> = input
        .door_hps
        .into_iter()
        .map(|d| (d.door_id, d.hp))
        .collect();
    plan_roster(&PlanRosterInput {
        members: &members,
        leader_id: input.leader_id,
        required: input.required,
        min_engineers: input.min_engineers as usize,
        approaches: &approaches,
        door_hps: &door_hps,
        seal_seconds: input.seal_seconds,
        duration_ms: input.duration_ms,
    })
    .map(|r| RosterPlanJs {
        parties: r.parties,
        engineers: r.engineers,
        reserve: r.reserve,
        reinforcements: r.reinforcements,
    })
}


#[napi(object)]
pub struct ManorSeedJs {
    pub seed_id: i32,
    pub level: i32,
    pub crop_id: i32,
    pub alternative: bool,
}

#[napi(object)]
pub struct HarvestItemJs {
    pub self_id: i32,
    pub amount: i32,
}

#[napi]
pub fn siege_manor_seed_by_id(seed_id: i32) -> Option<ManorSeedJs> {
    seed_by_id(seed_id).map(|s| ManorSeedJs {
        seed_id: s.seed_id,
        level: s.level,
        crop_id: s.crop_id,
        alternative: s.alternative,
    })
}

#[napi]
pub fn siege_manor_all_seeds() -> Vec<ManorSeedJs> {
    MANOR_SEEDS
        .iter()
        .map(|s| ManorSeedJs {
            seed_id: s.seed_id,
            level: s.level,
            crop_id: s.crop_id,
            alternative: s.alternative,
        })
        .collect()
}

#[napi]
pub fn siege_manor_harvest_items(
    seed_id: i32,
    target_level: i32,
    skill_ids: Vec<i32>,
) -> Vec<HarvestItemJs> {
    harvest_items(seed_id, target_level, &skill_ids)
        .into_iter()
        .map(|h| HarvestItemJs {
            self_id: h.self_id,
            amount: h.amount,
        })
        .collect()
}

#[napi(object)]
pub struct WalkingRoadJs {
    pub key: String,
    pub waypoints: Vec<Point3Js>,
    pub length: f64,
}

#[napi]
pub fn siege_gludio_roads() -> Vec<WalkingRoadJs> {
    gludio_roads()
        .into_iter()
        .map(|r| WalkingRoadJs {
            key: r.key,
            waypoints: r.waypoints.into_iter().map(Into::into).collect(),
            length: r.length,
        })
        .collect()
}

#[napi]
pub fn siege_static_castle_roads(castle_id: u32) -> Vec<WalkingRoadJs> {
    static_castle_roads(castle_id)
        .into_iter()
        .map(|r| WalkingRoadJs {
            key: r.key,
            waypoints: r.waypoints.into_iter().map(Into::into).collect(),
            length: r.length,
        })
        .collect()
}

#[napi]
pub fn siege_floran_to_dion_road() -> WalkingRoadJs {
    let r = floran_to_dion_road();
    WalkingRoadJs {
        key: r.key,
        waypoints: r.waypoints.into_iter().map(Into::into).collect(),
        length: r.length,
    }
}

#[napi(object)]
pub struct RoadMetricJs {
    pub key: String,
    pub first: Point3Js,
    pub last: Point3Js,
    pub length: f64,
}

#[napi(object)]
pub struct TeleportHopJs {
    pub from_town: String,
    pub npc_id: u32,
    pub dest_id: u32,
    pub point: Point3Js,
    pub price: f64,
    pub dest_town: Option<String>,
}

#[napi(object)]
pub struct RouteChoiceJs {
    pub seconds: f64,
    pub fee: f64,
    pub first_npc_id: Option<u32>,
    pub first_dest_id: Option<u32>,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn siege_plan_town_route(
    roads: Vec<RoadMetricJs>,
    edges: Vec<TeleportHopJs>,
    start: String,
    from: Point3Js,
    camp: Point3Js,
    speed: f64,
    adena: f64,
    by_fare: bool,
) -> Option<RouteChoiceJs> {
    let core_roads: Vec<RoadMetric> = roads
        .into_iter()
        .map(|r| RoadMetric {
            key: r.key,
            first: r.first.into(),
            last: r.last.into(),
            length: r.length,
        })
        .collect();
    let core_edges: Vec<TeleportHop> = edges
        .into_iter()
        .map(|e| TeleportHop {
            from_town: e.from_town,
            npc_id: e.npc_id,
            dest_id: e.dest_id,
            point: e.point.into(),
            price: e.price,
            dest_town: e.dest_town,
        })
        .collect();
    plan_town_route(
        &core_roads,
        &core_edges,
        &start,
        from.into(),
        camp.into(),
        speed,
        adena,
        by_fare,
    )
    .map(|c| RouteChoiceJs {
        seconds: c.seconds,
        fee: c.fee,
        first_npc_id: c.first_npc_id,
        first_dest_id: c.first_dest_id,
    })
}

#[napi(object)]
pub struct PosHeadJs {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub head: i32,
}

impl From<PosHead> for PosHeadJs {
    fn from(p: PosHead) -> Self {
        PosHeadJs {
            loc_x: p.loc_x,
            loc_y: p.loc_y,
            loc_z: p.loc_z,
            head: p.head,
        }
    }
}

#[napi(object)]
pub struct CatalogZoneJs {
    pub bounds: Option<Vec<f64>>,
    pub points: Option<Vec<Vec<f64>>>,
    pub areas: Option<Vec<Vec<f64>>>,
}

impl From<ZoneAreaDef> for CatalogZoneJs {
    fn from(z: ZoneAreaDef) -> Self {
        if !z.areas.is_empty() {
            return CatalogZoneJs {
                bounds: None,
                points: None,
                areas: Some(z.areas.iter().map(|a| a.to_vec()).collect()),
            };
        }
        CatalogZoneJs {
            bounds: Some(z.bounds.to_vec()),
            points: if z.points.is_empty() {
                None
            } else {
                Some(z.points.iter().map(|p| p.to_vec()).collect())
            },
            areas: None,
        }
    }
}

#[napi(object)]
pub struct CatalogNpcRefJs {
    pub npc_id: u32,
    pub position: PosHeadJs,
}

#[napi(object)]
pub struct CatalogArtifactJs {
    pub npc_id: u32,
    pub position: PosHeadJs,
    pub required_doors: Option<Vec<u32>>,
}

#[napi(object)]
pub struct CatalogDoormanJs {
    pub npc_id: u32,
    pub position: PosHeadJs,
    pub group: String,
}

#[napi(object)]
pub struct CatalogDoorJs {
    pub id: u32,
    pub group: String,
    pub position: PosHeadJs,
    pub bounds: Vec<f64>,
    pub hp: f64,
    pub p_def: i32,
    pub m_def: i32,
    pub footprint: Option<Vec<Vec<f64>>>,
    pub interior: Option<bool>,
    pub default_open: Option<bool>,
    pub invulnerable: Option<bool>,
}

impl From<&CatalogDoorDef> for CatalogDoorJs {
    fn from(d: &CatalogDoorDef) -> Self {
        CatalogDoorJs {
            id: d.id,
            group: d.group.to_string(),
            position: d.position.into(),
            bounds: d.bounds.to_vec(),
            hp: d.hp as f64,
            p_def: d.p_def,
            m_def: d.m_def,
            footprint: d.footprint.map(|f| f.chunks_exact(2).map(|p| vec![p[0], p[1]]).collect()),
            interior: if d.interior { Some(true) } else { None },
            default_open: if d.default_open { Some(true) } else { None },
            invulnerable: if d.invulnerable { Some(true) } else { None },
        }
    }
}

#[napi(object)]
pub struct CatalogTowerJs {
    pub id: u32,
    pub npc_id: u32,
    pub position: PosHeadJs,
}

#[napi(object)]
pub struct GludioSiegeDefJs {
    pub id: u32,
    pub name: String,
    pub herald: CatalogNpcRefJs,
    pub artifact: CatalogArtifactJs,
    pub battlefield: CatalogZoneJs,
    pub castle_grounds: CatalogZoneJs,
    pub headquarters_field: CatalogZoneJs,
    pub no_headquarters: CatalogZoneJs,
    pub defender_restart: PosHeadJs,
    pub doors: Vec<CatalogDoorJs>,
    pub towers: Vec<CatalogTowerJs>,
    pub guards: Vec<Vec<f64>>,
}

#[napi(object)]
pub struct CastleCatalogDefJs {
    pub id: u32,
    pub name: String,
    pub schedule_offset_hours: i32,
    pub town: String,
    pub gatekeeper_ids: Vec<u32>,
    pub herald: CatalogNpcRefJs,
    pub artifacts: Vec<CatalogArtifactJs>,
    pub doormen: Vec<CatalogDoormanJs>,
    pub battlefield: CatalogZoneJs,
    pub castle_grounds: CatalogZoneJs,
    pub exit: PosHeadJs,
    pub defender_restart: PosHeadJs,
    pub doors: Vec<CatalogDoorJs>,
    pub towers: Vec<CatalogTowerJs>,
    pub guards: Vec<Vec<f64>>,
}

#[napi(object)]
pub struct SiegeNpcTemplateInfoJs {
    pub kind: String,
    pub name: String,
    pub title: String,
    pub level: i32,
    pub hostile: bool,
}

#[napi(object)]
pub struct SiegeNpcBaseJs {
    pub str: i32,
    pub con: i32,
    pub dex: i32,
    pub int: i32,
    pub wit: i32,
    pub men: i32,
}

#[napi(object)]
pub struct SiegeNpcStatsJs {
    pub p_atk: f64,
    pub p_atk_rnd: f64,
    pub p_def: f64,
    pub m_atk: f64,
    pub m_def: f64,
    pub atk_spd: f64,
    pub cast_spd: f64,
    pub atk_radius: f64,
    pub accur: f64,
    pub aggro_radius: f64,
}

#[napi(object)]
pub struct SiegeNpcSpeedJs {
    pub walk: f64,
    pub run: f64,
}

#[napi(object)]
pub struct SiegeNpcVitalsJs {
    pub max_hp: f64,
    pub max_mp: f64,
    pub rev_hp: f64,
    pub rev_mp: f64,
    pub corpse_time: f64,
}

#[napi(object)]
pub struct SiegeNpcCollisionJs {
    pub radius: f64,
    pub size: f64,
}

#[napi(object)]
pub struct SiegeNpcEquipmentJs {
    pub weapon: i32,
    pub shield: i32,
    pub reuse_time: i32,
}

#[napi(object)]
pub struct SiegeNpcClanJs {
    pub clan_name: String,
    pub help_radius: i32,
}

#[napi(object)]
pub struct SiegeNpcRewardsJs {
    pub exp: f64,
    pub sp: f64,
}

#[napi(object)]
pub struct SiegeNpcTemplateJs {
    pub self_id: u32,
    pub template: SiegeNpcTemplateInfoJs,
    pub base: SiegeNpcBaseJs,
    pub stats: SiegeNpcStatsJs,
    pub speed: SiegeNpcSpeedJs,
    pub vitals: SiegeNpcVitalsJs,
    pub collision: SiegeNpcCollisionJs,
    pub equipment: SiegeNpcEquipmentJs,
    pub clan: SiegeNpcClanJs,
    pub rewards: SiegeNpcRewardsJs,
}

#[napi(object)]
pub struct GuardSkillJs {
    pub npc_id: u32,
    pub skill_id: u32,
    pub level: u32,
}

#[napi(object)]
pub struct SiegeCatalogJs {
    pub castles: Vec<CastleCatalogDefJs>,
    pub npcs: Vec<SiegeNpcTemplateJs>,
    pub guard_skills: Vec<GuardSkillJs>,
}

#[napi]
pub fn siege_gludio_definition() -> GludioSiegeDefJs {
    let g: &GludioSiegeDef = &GLUDIO_DEF;
    GludioSiegeDefJs {
        id: g.id,
        name: g.name.to_string(),
        herald: CatalogNpcRefJs {
            npc_id: g.herald.npc_id,
            position: g.herald.position.into(),
        },
        artifact: CatalogArtifactJs {
            npc_id: g.artifact.npc_id,
            position: g.artifact.position.into(),
            required_doors: None,
        },
        battlefield: g.battlefield.into(),
        castle_grounds: g.castle_grounds.into(),
        headquarters_field: g.headquarters_field.into(),
        no_headquarters: g.no_headquarters.into(),
        defender_restart: g.defender_restart.into(),
        doors: g.doors.iter().map(Into::into).collect(),
        towers: g
            .towers
            .iter()
            .map(|t| CatalogTowerJs {
                id: t.id,
                npc_id: t.npc_id,
                position: t.position.into(),
            })
            .collect(),
        guards: g
            .guards
            .iter()
            .map(|row| row.iter().map(|&v| v as f64).collect())
            .collect(),
    }
}

#[napi]
pub fn siege_castle_catalog() -> SiegeCatalogJs {
    SiegeCatalogJs {
        castles: CASTLE_DEFS
            .iter()
            .map(|c| CastleCatalogDefJs {
                id: c.id,
                name: c.name.to_string(),
                schedule_offset_hours: c.schedule_offset_hours,
                town: c.town.to_string(),
                gatekeeper_ids: c.gatekeeper_ids.to_vec(),
                herald: CatalogNpcRefJs {
                    npc_id: c.herald.npc_id,
                    position: c.herald.position.into(),
                },
                artifacts: c
                    .artifacts
                    .iter()
                    .map(|a| CatalogArtifactJs {
                        npc_id: a.npc_id,
                        position: a.position.into(),
                        required_doors: if a.required_doors.is_empty() {
                            None
                        } else {
                            Some(a.required_doors.to_vec())
                        },
                    })
                    .collect(),
                doormen: c
                    .doormen
                    .iter()
                    .map(|d| CatalogDoormanJs {
                        npc_id: d.npc_id,
                        position: d.position.into(),
                        group: d.group.to_string(),
                    })
                    .collect(),
                battlefield: c.battlefield.into(),
                castle_grounds: c.castle_grounds.into(),
                exit: c.exit.into(),
                defender_restart: c.defender_restart.into(),
                doors: c.doors.iter().map(Into::into).collect(),
                towers: c
                    .towers
                    .iter()
                    .map(|t| CatalogTowerJs {
                        id: t.id,
                        npc_id: t.npc_id,
                        position: t.position.into(),
                    })
                    .collect(),
                guards: c
                    .guards
                    .iter()
                    .map(|row| row.iter().map(|&v| v as f64).collect())
                    .collect(),
            })
            .collect(),
        npcs: SIEGE_NPC_TEMPLATES
            .iter()
            .map(|n| SiegeNpcTemplateJs {
                self_id: n.self_id,
                template: SiegeNpcTemplateInfoJs {
                    kind: n.kind.to_string(),
                    name: n.name.to_string(),
                    title: n.title.to_string(),
                    level: n.level,
                    hostile: n.hostile,
                },
                base: SiegeNpcBaseJs {
                    str: n.str_stat,
                    con: n.con_stat,
                    dex: n.dex_stat,
                    int: n.int_stat,
                    wit: n.wit_stat,
                    men: n.men_stat,
                },
                stats: SiegeNpcStatsJs {
                    p_atk: n.p_atk,
                    p_atk_rnd: n.p_atk_rnd,
                    p_def: n.p_def,
                    m_atk: n.m_atk,
                    m_def: n.m_def,
                    atk_spd: n.atk_spd,
                    cast_spd: n.cast_spd,
                    atk_radius: n.atk_radius,
                    accur: n.accur,
                    aggro_radius: n.aggro_radius,
                },
                speed: SiegeNpcSpeedJs {
                    walk: n.walk,
                    run: n.run,
                },
                vitals: SiegeNpcVitalsJs {
                    max_hp: n.max_hp,
                    max_mp: n.max_mp,
                    rev_hp: n.rev_hp,
                    rev_mp: n.rev_mp,
                    corpse_time: n.corpse_time,
                },
                collision: SiegeNpcCollisionJs {
                    radius: n.collision_radius,
                    size: n.collision_size,
                },
                equipment: SiegeNpcEquipmentJs {
                    weapon: n.weapon,
                    shield: n.shield,
                    reuse_time: n.reuse_time,
                },
                clan: SiegeNpcClanJs {
                    clan_name: n.clan_name.to_string(),
                    help_radius: n.help_radius,
                },
                rewards: SiegeNpcRewardsJs {
                    exp: n.exp,
                    sp: n.sp,
                },
            })
            .collect(),
        guard_skills: GUARD_SKILLS
            .iter()
            .map(|gs| GuardSkillJs {
                npc_id: gs.npc_id,
                skill_id: gs.skill_id,
                level: gs.level,
            })
            .collect(),
    }
}

