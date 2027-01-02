//! Battle casualties wait for a real resurrection. Only a standing flag
//! permits attackers to restart in the field. Defenders share the normal
//! mass teleporter queue with connected characters.
use super::super::{
    living_world::{reset_bot_resolve_window, stop_bot_movement},
    revival,
};
use super::*;
use assembly::Army;
use castle::SiegeFaction;
use l2_bot_travel_core::travel_ways::{TOWNS, town_idx_by_key};
use l2_siege_core::catalog_data::CASTLE_DEFS;

pub(super) fn town(cid: u32) -> Point {
    if let Some(c) = CASTLE_DEFS.iter().find(|c| c.id == cid) {
        return (
            c.exit.loc_x as i32,
            c.exit.loc_y as i32,
            c.exit.loc_z as i32,
        );
    }
    let t = &TOWNS[town_idx_by_key("gludin_village").expect("Gludio siege exit")];
    (t.loc_x as i32, t.loc_y as i32, t.loc_z as i32)
}

pub(super) fn teleport(l: &mut LivingWorld, idx: usize, to: Point, now: i64) {
    let b = &mut l.bots[idx];
    (b.loc_x, b.loc_y, b.loc_z) = to;
    stop_bot_movement(b, now);
    reset_bot_resolve_window(b, now);
    b.needs_geo_snap = true;
    b.geo_snap_epoch = b.geo_snap_epoch.wrapping_add(1);
    l.bot_visibility.invalidate_stats(b.id);
    l.bot_visibility.pve.remove(&b.id);
}

fn destination(w: &LoadedWorldData, s: &WorldState, cid: u32, b: &BotState) -> Point {
    let (x, y, z) = (b.loc_x.into(), b.loc_y.into(), b.loc_z.into());
    let participant = castle::active_siege_participant(s, b.clan_id, x, y, z);
    match participant {
        Some((c, SiegeFaction::Attacker)) if c == cid => {
            castle::can_restart_at_hq(s, b.clan_id, x, y, z).unwrap_or_else(|| town(cid))
        }
        Some((c, SiegeFaction::Defender)) if c == cid => w
            .castle_services
            .castle(cid)
            .and_then(|c| c.npcs.iter().find(|n| n.role == "mass"))
            .map(|n| (n.loc_x, n.loc_y, n.loc_z))
            .or_else(|| castle::castle_defender_restart_coords(cid))
            .unwrap_or_else(|| town(cid)),
        _ => town(cid),
    }
}

impl Army {
    pub(super) fn casualties(&mut self, w: &LoadedWorldData, s: &mut WorldState, now: i64) {
        for m in &mut self.members {
            if !m.deployed {
                continue;
            }
            let l = &s.sim.living;
            let Some(&idx) = l.by_id.get(&m.id) else {
                continue;
            };
            let b = &l.bots[idx];
            if !b.dead {
                continue;
            }
            m.action = fight::Action::Wait;
            m.cast = None;
            if now < b.respawn_at_ms {
                continue;
            }
            // A committed cast can outlast the 12 second restart timer.
            // Extend only for a live provider and this particular death.
            if let Some(until) = self.parties[m.party]
                .iter()
                .filter_map(|id| {
                    let actor = &l.bots[*l.by_id.get(id)?];
                    if actor.dead || actor.activity != "siege" {
                        return None;
                    }
                    l.bot_visibility.pve.get(id)?.raising(m.id, b.deaths)
                })
                .max()
                .filter(|&t| t.saturating_add(1000) > now as u64)
            {
                s.sim.living.bots[idx].respawn_at_ms = (until as i64).saturating_add(1000);
                continue;
            }
            let to = destination(w, s, self.castle, b);
            let l = &mut s.sim.living;
            revival::restart_in_siege(&mut l.bots[idx], now);
            teleport(l, idx, to, now);
            l.chatter.revived(m.id);
            m.gathered = false;
            m.journey.restart();
            m.progress = 0;
            m.seal_wait = None;
        }
    }
}

fn on_platform(s: &WorldState, cid: u32, bounds: [f64; 6], idx: usize) -> bool {
    let b = &s.sim.living.bots[idx];
    if b.activity != "siege" || b.dead || s.char_to_conn.contains_key(&b.id) {
        return false;
    }
    let (x, y, z) = (b.loc_x.into(), b.loc_y.into(), b.loc_z.into());
    let p = l2_siege_core::profiles_data::Point3 {
        loc_x: x,
        loc_y: y,
        loc_z: z,
    };
    rules::contains_area_slice(p, bounds, &[])
        && castle::active_siege_participant(s, b.clan_id, x, y, z)
            == Some((cid, SiegeFaction::Defender))
}

pub(super) fn await_platform(
    w: &LoadedWorldData,
    s: &mut WorldState,
    cid: u32,
    idx: usize,
    now: i64,
) -> bool {
    let Some(bounds) = w
        .castle_services
        .castle(cid)
        .filter(|c| c.mass_arrival.is_some())
        .and_then(|c| c.mass_bounds)
    else {
        return false;
    };
    if !on_platform(s, cid, bounds, idx) {
        return false;
    }
    let when = s
        .now_ms()
        .saturating_add(castle::mass_teleporter_delay_ms(s, cid));
    s.npc_world
        .siege_runtime
        .pending_mass_teleports
        .entry(cid)
        .or_insert(castle::PendingMassTeleport {
            execute_at_ms: when,
            scheduled_during_siege: true,
        });
    stop_bot_movement(&mut s.sim.living.bots[idx], now);
    true
}

pub(in crate::game_server) fn mass_arrival(
    s: &mut WorldState,
    cid: u32,
    bounds: [f64; 6],
    dest: Point,
) {
    let now = s.epoch_now_ms();
    let ids: Vec<usize> = s
        .sim
        .living
        .siege
        .assigned
        .keys()
        .filter_map(|id| s.sim.living.by_id.get(id).copied())
        .filter(|&idx| on_platform(s, cid, bounds, idx))
        .collect();
    for idx in ids {
        teleport(&mut s.sim.living, idx, dest, now)
    }
}
