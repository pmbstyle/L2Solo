//! Recheck siege allegiance on impact, including delayed hits and servitors.
//! A previous target selection is never an authorization to deal damage.
use super::*;

pub(in crate::game_server) fn rival(s: &WorldState, cid: u32, clan: i64) -> bool {
    s.npc_world
        .siege_runtime
        .hqs
        .iter()
        .any(|(&(c, id), h)| c == cid && id != clan && h.alive)
}

pub(super) fn participant(s: &WorldState, source: u32) -> Option<(i64, u32, SiegeFaction, bool)> {
    let id = s
        .npc_world
        .summons
        .get(&source)
        .map_or(source, |pet| pet.owner_char_id as u32);
    let actor = s.hot_world.get_entity(id)?;
    if actor.flags & FLAG_ALIVE == 0 {
        return None;
    }
    let (clan, bot) = if let Some(conn) = s.char_to_conn.get(&i64::from(id)) {
        (s.sessions.get(conn)?.actor.as_ref()?.clan_id, false)
    } else {
        (siege_bot_clan(s, id)?, true)
    };
    let (cid, side) =
        active_siege_participant(s, clan, actor.x.into(), actor.y.into(), actor.z.into())?;
    Some((clan, cid, side, bot))
}

pub(in crate::game_server) fn can_harm(s: &WorldState, source: u32, target: u32) -> bool {
    let rt = &s.npc_world.siege_runtime;
    if rt.guard_by_object_id.is_empty()
        && rt.towers.is_empty()
        && rt.hq_by_object_id.is_empty()
        && rt.artifact_by_object_id.is_empty()
    {
        return true;
    }
    if rt.artifact_by_object_id.contains_key(&target) {
        return false;
    }
    let flag = rt.hq_by_object_id.get(&target).copied();
    let tower = rt.towers.get(&target);
    let guard = rt.guard_by_object_id.get(&target);
    if flag.is_none() && guard.is_none() && tower.is_none() {
        return true;
    }
    if rt.guard_by_object_id.contains_key(&source) {
        return flag.is_some() && guards::may_hit(s, source, target);
    }
    if flag.is_some() {
        if !is_npc_attackable_by_actor(s, target, source, true) {
            return false;
        }
        // Players and their summons follow the HQ permission advertised in
        // SiegeNpcInfo. Autonomous units also need orders for this castle.
        let owner = s.npc_world.summons.get(&source)
            .map_or(i64::from(source), |pet| pet.owner_char_id);
        if s.char_to_conn.contains_key(&owner) {
            return s.hot_world.get_entity(owner as u32)
                .is_some_and(|actor| actor.flags & FLAG_ALIVE != 0);
        }
    }
    let Some((clan, cid, side, bot)) = participant(s, source) else {
        return false;
    };
    if let Some((c, owner)) = flag {
        if c != cid || owner == clan || !has_alive_hq_for_clan(s, cid, owner) {
            return false;
        }
        return side != SiegeFaction::Defender
            || s.sim
                .sieges
                .iter()
                .find(|p| p.id == cid)
                .is_some_and(|p| siege_side(p, rt, owner) != Some(SiegeFaction::Defender));
    }
    if side != SiegeFaction::Attacker {
        return false;
    }
    if let Some(t) = tower {
        return t.alive && t.castle_id == cid && (!bot || !rival(s, cid, clan));
    }
    guard
        .and_then(|&i| rt.guards.get(i))
        .is_some_and(|g| !g.dead && g.object_id == Some(target) && g.castle_id == cid)
}

pub(super) fn may_break_door(s: &WorldState, source: u32, door: &CastleDoorState) -> bool {
    if door.invulnerable
        || door.open
        || door.is_destroyed()
        || match s.npc_world.summons.get(&source) {
            Some(pet) => !pet.weapon.as_ref().is_some_and(|w| w.striking(door)),
            None => door.group == "wall",
        }
    {
        return false;
    }
    let Some((clan, cid, SiegeFaction::Attacker, bot)) = participant(s, source) else {
        return false;
    };
    cid == door.castle_id && (!bot || !rival(s, cid, clan))
}

pub(in crate::game_server) fn outer_breached(s: &WorldState, cid: u32) -> bool {
    let mut outer = false;
    for d in s.npc_world.siege_runtime.doors.values() {
        if d.castle_id == cid && matches!(d.group, "outer" | "wall") {
            if d.open || d.is_destroyed() {
                return true;
            }
            outer = true;
        }
    }
    !outer
}

#[cfg(feature = "bots")]
pub(super) fn bot_seal(s: &WorldState, cid: u32, clan: i64) -> Result<(), &'static str> {
    use l2_siege_core::campaign::{Objective, campaign};
    if rival(s, cid, clan) {
        return Err("Destroy rival headquarters first.");
    }
    let route = campaign(cid).ok_or("No assault route.")?;
    let rt = &s.npc_world.siege_runtime;
    let opened = rt.doors.values().any(|d| {
        d.castle_id == cid
            && (d.open || d.is_destroyed())
            && (d.group == "outer" || route.approaches.iter().any(|g| g.door == d.door_id))
    });
    if !opened {
        return Err("The outer defenses must be breached first.");
    }
    for step in &route.steps {
        if let Objective::Tower(t) = step
            && !rt
                .towers
                .values()
                .any(|v| v.castle_id == cid && v.tower_id == t.id as u32 && !v.alive)
        {
            return Err("Destroy the life towers along the assault route first.");
        }
    }
    Ok(())
}
