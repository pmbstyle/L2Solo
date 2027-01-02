//! JS Siege/Runtime.siegeTeleportBlocked. Use the same C4 gate list,
//! town radius and 3-D battlefield test for actors and march planning.
use super::*;
use crate::game_server::teleport::GatekeeperDestination;
#[cfg(feature = "bots")]
type Point = (i32, i32, i32);

pub(in crate::game_server) fn town(cid: u32) -> Option<&'static str> {
    if cid == GLUDIO_DEF.id {
        Some("gludio_town")
    } else {
        CASTLE_DEFS.iter().find(|c| c.id == cid).map(|c| c.town)
    }
}

fn closes(cid: u32, npc: u32, d: GatekeeperDestination) -> bool {
    let (x, y, z) = (d.loc_x as f64, d.loc_y as f64, d.loc_z as f64);
    if cid == GLUDIO_DEF.id && npc == 7256
        || CASTLE_DEFS
            .iter()
            .any(|c| c.id == cid && c.gatekeeper_ids.contains(&npc))
    {
        return true;
    }
    if battlefield_for_castle(cid).is_some_and(|a| zone_contains(a, x, y, z)) {
        return true;
    }
    town(cid)
        .and_then(l2_world_data::restart::town)
        .is_some_and(|t| {
            let dx = x - t.loc_x as f64;
            let dy = y - t.loc_y as f64;
            let dz = z - t.loc_z as f64;
            dx * dx + dy * dy + dz * dz < 3000. * 3000.
        })
}

pub(in crate::game_server) fn blocked(
    s: &WorldState,
    npc: u32,
    d: GatekeeperDestination,
    upcoming: Option<u32>,
) -> bool {
    upcoming.is_some_and(|id| closes(id, npc, d))
        || s.sim
            .sieges
            .iter()
            .any(|c| c.active && Some(c.id) != upcoming && closes(c.id, npc, d))
}

#[cfg(feature = "bots")]
pub(in crate::game_server) fn field(cid: u32, (x, y, z): Point) -> bool {
    battlefield_for_castle(cid).is_some_and(|a| zone_contains(a, x as f64, y as f64, z as f64))
}

#[cfg(feature = "bots")]
pub(in crate::game_server) fn safe_rally(cid: u32, p: Point) -> bool {
    field(cid, p)
        && castle_grounds_zone(cid)
            .is_some_and(|a| !zone_contains(a, p.0 as f64, p.1 as f64, p.2 as f64))
}

#[cfg(feature = "bots")]
pub(in crate::game_server) fn camp(cid: u32, p: Point) -> bool {
    let contains = |area| zone_contains(area, p.0 as f64, p.1 as f64, p.2 as f64);
    safe_rally(cid, p)
        && castle_hq_zones(cid).is_none_or(|(yes, no)| contains(yes) && !contains(no))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closes_only_the_right_departures_towns_and_battlefields() {
        let mut d = GatekeeperDestination {
            loc_x: -80752,
            loc_y: 149776,
            loc_z: -3040,
            price: 100,
        };
        assert!(closes(1, 7256, d));
        assert!(!closes(2, 7256, d));
        for c in CASTLE_DEFS {
            assert!(closes(c.id, c.gatekeeper_ids[0], d));
            let t = l2_world_data::restart::town(c.town).unwrap();
            let t = GatekeeperDestination {
                loc_x: t.loc_x,
                loc_y: t.loc_y,
                loc_z: t.loc_z,
                price: 0,
            };
            assert!(closes(c.id, 0, t));
        }
        d.loc_x = -12736;
        d.loc_y = 122816;
        d.loc_z = -3112;
        assert!(closes(1, 0, d));
        d.loc_z += 3000;
        assert!(!closes(1, 0, d));
        d.loc_x = -18108;
        d.loc_y = 108068;
        d.loc_z = -2448;
        assert!(closes(1, 0, d));
    }
}
