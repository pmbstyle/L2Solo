//! Physical leashes and Orfen's GetPlayer. Never grant a kill, reload
//! HP or silently move a party through a gated entrance.
use super::*;
use crate::{
    data_loader::NpcSpawnCoord,
    game_server::{npc_world, skills, teleport},
};

fn inside(point: &EntitySnapshot, zone: &[(i32, i32)]) -> bool {
    if !(-5796. ..=-3796.).contains(&point.z) || zone.len() < 3 {
        return false;
    }
    let (x, y) = (f64::from(point.x), f64::from(point.y));
    let mut odd = false;
    let mut last = zone[zone.len() - 1];
    for &next in zone {
        let (a, b, c, d) = (
            f64::from(last.0),
            f64::from(last.1),
            f64::from(next.0),
            f64::from(next.1),
        );
        if (b > y) != (d > y) && x < (c - a) * (y - b) / (d - b) + a {
            odd = !odd;
        }
        last = next;
    }
    odd
}

fn coords(s: &WorldState, id: u32) -> Option<NpcSpawnCoord> {
    let p = alive(s, id)?;
    Some(NpcSpawnCoord {
        loc_x: p.x.round() as i32,
        loc_y: p.y.round() as i32,
        loc_z: p.z.round() as i32,
        head: s.npc_world.npcs.get(&id)?.head,
    })
}

pub(super) fn relocate(s: &mut WorldState, id: u32, to: NpcSpawnCoord, out: &mut Vec<OutboundCmd>) {
    if alive(s, id).is_none() {
        return;
    }
    if s.npc_world.grand.pending.iter().any(|c| c.caster == id) {
        s.npc_world.grand.pending.retain(|c| c.caster != id);
        casts::cancel(s, id, out);
    }
    end_npc_fight(s, id, out);
    s.npc_world.npc_hate.remove(&id);
    s.npc_world.npc_damage_contrib.remove(&id);
    s.npc_world.drop_attacker_levels.remove(&id);
    if let Some(n) = s.npc_world.npcs.get_mut(&id) {
        (n.home_x, n.home_y, n.home_z) = (to.loc_x, to.loc_y, to.loc_z);
    }
    npc_world::teleport_npc_to(s, id, to.loc_x, to.loc_y, to.loc_z, to.head, out);
}

fn recall_pack(
    s: &mut WorldState,
    id: u32,
    template: u32,
    radius: f64,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(position) = alive(s, id) else {
        return;
    };
    let Some(to) = coords(s, id) else {
        return;
    };
    let strays = guards(s, id)
        .filter(|&g| native(s, g, template).is_some_and(|m| distance(&position, &m) > radius))
        .collect::<Vec<_>>();
    for g in strays {
        relocate(s, g, to, out);
    }
}

pub(super) fn patrol(
    world: &LoadedWorldData,
    s: &mut WorldState,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let rules = &world.grand_bosses;
    s.npc_world.grand.next_patrol = now.saturating_add(10_000);
    if rules.by_id.is_empty() {
        return;
    }
    let queen_due = now >= s.npc_world.grand.next_queen;
    let mut queen = None;
    let mut orfen = None;
    for &id in &s.npc_world.raid_objects {
        let Some(n) = s.npc_world.npcs.get(&id).filter(|n| !n.dead) else {
            continue;
        };
        match n.template.self_id {
            QUEEN if queen_due => queen = Some(id),
            ORFEN => orfen = Some(id),
            _ => {}
        }
    }
    if let Some(id) = queen
        && let Some(at) = alive(s, id)
        && let Some(&site) = rules.by_id.get(&QUEEN).and_then(|r| r.sites.first())
    {
        s.npc_world.grand.next_queen = now.saturating_add(120_000);
        if f64::from(at.x - site.loc_x as f32)
            .hypot(f64::from(at.y - site.loc_y as f32))
            .hypot(f64::from(at.z - site.loc_z as f32))
            > 10000.
        {
            relocate(s, id, site, out);
        }
        recall_pack(s, id, ROYAL, 10000., out);
    }
    s.npc_world.grand.orfen = orfen;
    let Some(id) = orfen else {
        s.npc_world.grand.lair = None;
        return;
    };
    let Some(at) = alive(s, id) else {
        return;
    };
    let in_lair = s.npc_world.grand.lair == Some(id);
    let outside = !inside(&at, &rules.orfen_zone);
    if (in_lair && at.hp > at.max_hp * 0.95) || (!in_lair && outside) {
        if let Some(sites) = rules
            .by_id
            .get(&ORFEN)
            .map(|r| &r.sites)
            .filter(|v| !v.is_empty())
        {
            let choice =
                ((s.npc_world.rng.next_f64() * sites.len() as f64) as usize).min(sites.len() - 1);
            relocate(s, id, sites[choice], out);
            s.npc_world.grand.lair = None;
        }
    } else if in_lair
        && outside
        && let Some(lair) = rules.orfen_lair
    {
        relocate(s, id, lair, out);
    }
    recall_pack(s, id, RIBA, 3000., out);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn pull(
    world: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    boss: u32,
    target: u32,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(at) = native(s, boss, ORFEN) else {
        return;
    };
    if !alive(s, target).is_some_and(|p| distance(&at, &p) <= 1000.) {
        return;
    }
    let Some(point) = coords(s, boss) else {
        return;
    };
    if let Some(&conn) = s.char_to_conn.get(&i64::from(target)) {
        skills::interrupt_player_cast(s, conn, out);
        if !teleport::teleport_to_with_deps(
            world,
            store,
            s,
            conn,
            point.loc_x,
            point.loc_y,
            point.loc_z,
            point.head,
            false,
            s.npc_world.aoi_radius,
            s.npc_world.show_monster_level,
            out,
        ) {
            return;
        }
    } else if s.npc_world.summons.contains_key(&target) {
        relocate(s, target, point, out);
    } else {
        #[cfg(feature = "bots")]
        if !crate::game_server::bots::pull_to_boss(s, target, point, now, out) {
            return;
        }
        #[cfg(not(feature = "bots"))]
        return;
    }
    casts::start(world, s, boss, target, 4064, now, out);
}

// Two temporary chamber exits, only on a real Core death.
pub(super) fn doors(
    world: &LoadedWorldData,
    s: &mut WorldState,
    object: u32,
    _now: u64,
    out: &mut Vec<OutboundCmd>,
) {
    if !s
        .npc_world
        .npcs
        .get(&object)
        .is_some_and(|n| n.dead && n.template.self_id == CORE)
    {
        return;
    }
    for (x, y, z) in [(16502, 110165, -6394), (18948, 110166, -6397)] {
        npc_world::spawn_quest_npc(world, s, 0, 0, 12053, x, y, z, 900000, out);
    }
}
