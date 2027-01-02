//! Player actions and autonomous engineers share the same summoned NPC,
//! ownership checks, shot clock, visibility packets and castle damage path.
use super::*;
use crate::game_server::{aoi::broadcast_to_npc_viewers, effects, summon};
use l2_c4_protocol::game_responses::{
    encode_magic_skill_canceld, encode_magic_skill_launched, encode_skill_started,
};
use l2_hot_combat_core::{c4_calc_melee_damage, can_cast};
use l2_hot_world_core::{FLAG_ALIVE, FLAG_MOVING};

pub(in crate::game_server) fn is_engine(skill: u32) -> bool {
    matches!(skill, 13 | 299)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Commission {
    castle: u32,
    clan: i64,
    bot: bool,
    shot: u32,
}

fn commission(s: &WorldState, id: u32, skill: u32, npc: u32) -> Option<Commission> {
    let shot = match (skill, npc) {
        (13, 12251) => 4079,
        (299, 12375) => 4230,
        _ => return None,
    };
    let (clan, castle, side, bot) = targets::participant(s, id)?;
    (side == SiegeFaction::Attacker).then_some(Commission {
        castle,
        clan,
        bot,
        shot,
    })
}

pub(in crate::game_server) fn may_summon(s: &WorldState, owner: u32, skill: u32, npc: u32) -> bool {
    !is_engine(skill) || commission(s, owner, skill, npc).is_some()
}

#[derive(Debug, Clone, Copy)]
struct Shot {
    target: u32,
    release: u64,
}

/// Only siege equipment needs these extra fields. Ordinary pets and servitors
/// never own a Commission, even if their master is a registered attacker.
#[derive(Debug, Clone)]
pub(in crate::game_server) struct Weapon {
    grant: Commission,
    pending: Option<Shot>,
    ready: u64,
    order: Option<u32>,
}

impl Weapon {
    pub(in crate::game_server) fn place(
        s: &WorldState,
        owner: u32,
        skill: u32,
        npc: u32,
    ) -> Option<Box<Self>> {
        Some(Box::new(Self {
            grant: commission(s, owner, skill, npc)?,
            pending: None,
            ready: 0,
            order: None,
        }))
    }

    pub(in crate::game_server) fn bot(&self) -> bool {
        self.grant.bot
    }

    pub(in crate::game_server) fn casting(&self) -> bool {
        self.pending.is_some()
    }

    #[cfg(feature = "bots")]
    pub(in crate::game_server) fn assign(&mut self, target: u32) {
        self.order = Some(target);
    }

    pub(super) fn striking(&self, door: &CastleDoorState) -> bool {
        self.pending.is_some_and(|p| p.target == door.object_id)
            && self.grant.castle == door.castle_id
    }
}

pub(in crate::game_server) fn valid(s: &WorldState, id: u32) -> bool {
    grant(s, id).is_some()
}

fn grant(s: &WorldState, id: u32) -> Option<Commission> {
    let pet = s.npc_world.summons.get(&id)?;
    let weapon = pet.weapon.as_ref()?;
    if let Some(target) = weapon.order {
        let door = s.npc_world.siege_runtime.doors.get(&target)?;
        if door.open || door.is_destroyed() || door.invulnerable {
            return None;
        }
    }
    let grant = weapon.grant;
    let npc = s.npc_world.npcs.get(&id)?;
    let snap = s.hot_world.get_entity(id)?;
    if npc.dead
        || snap.flags & FLAG_ALIVE == 0
        || s.npc_world.active_summon_for_owner(pet.owner_char_id) != Some(id)
    {
        return None;
    }
    let current = commission(
        s,
        pet.owner_char_id as u32,
        pet.summon_skill_id,
        npc.template.self_id,
    )?;
    (current == grant).then_some(grant)
}

pub(in crate::game_server) fn may_target(s: &WorldState, owner: u32, target: u32) -> bool {
    let Some(door) = s.npc_world.siege_runtime.doors.get(&target) else {
        return false;
    };
    let Some((clan, cid, SiegeFaction::Attacker, bot)) = targets::participant(s, owner) else {
        return false;
    };
    door.castle_id == cid
        && !door.invulnerable
        && !door.open
        && !door.is_destroyed()
        && (!bot || !targets::rival(s, cid, clan))
}

fn in_reach(s: &mut WorldState, id: u32, target: u32, range: i32, now: u64) -> bool {
    let Some(e) = s.hot_world.get_entity(id) else {
        return false;
    };
    let Some(d) = s.npc_world.siege_runtime.doors.get(&target) else {
        return false;
    };
    if e.flags & FLAG_MOVING != 0
        || !may_target(s, id, target)
        || !can_cast(&effects::npc_impairments(s, id, now), false)
    {
        return false;
    }
    let from = (e.x as i32, e.y as i32, e.z as i32);
    let (dx, dy, dz) = (
        d.x - f64::from(e.x),
        d.y - f64::from(e.y),
        d.z - f64::from(e.z),
    );
    let distance = dx.hypot(dy).hypot(dz);
    if distance > f64::from(range) + 32. {
        return false;
    }
    // Stop the ray just in front of the closed door's own barrier.
    let margin = (64. / distance.max(1.)).min(1.);
    let end = (
        (d.x - dx * margin).round() as i32,
        (d.y - dy * margin).round() as i32,
        (d.z - dz * margin).round() as i32,
    );
    s.geodata.has_line_of_sight(from, end)
}

pub(in crate::game_server) fn fire(
    w: &LoadedWorldData,
    s: &mut WorldState,
    id: u32,
    action: i32,
    target: u32,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(c) = grant(s, id) else { return false };
    let pet = &s.npc_world.summons[&id];
    let weapon = pet.weapon.as_ref().expect("summon has an equipped weapon");
    if !matches!((action, c.shot), (1000, 4079) | (0x20 | 0x29, 4230))
        || weapon.order.is_some_and(|key| key != target)
        || weapon.casting()
        || now < weapon.ready
    {
        return false;
    }
    let owner = pet.owner_char_id as u32;
    let Some(def) = w.skill_def(c.shot) else {
        return false;
    };
    if def.resolve_level_def(1).is_none() || !in_reach(s, id, target, def.distance, now) {
        return false;
    }
    let e = s.hot_world.get_entity(id).expect("summon has a world entity");
    let pkt = encode_skill_started(
        id as i32,
        target as i32,
        c.shot as i32,
        1,
        def.hit_time,
        def.reuse,
        e.x as i32,
        e.y as i32,
        e.z as i32,
    );
    summon::stop_summon(s, id, out);
    let pet = s.npc_world.summons.get_mut(&id).expect("summon was resolved for this action");
    let weapon = pet.weapon.as_mut().expect("summon has an equipped weapon");
    weapon.ready = now.saturating_add(def.reuse.max(1) as u64);
    weapon.pending = Some(Shot {
        target,
        release: now.saturating_add(def.hit_time.max(1) as u64),
    });
    broadcast_to_npc_viewers(s, id, Some(owner), &pkt, out);
    true
}

pub(in crate::game_server) fn interrupt(s: &mut WorldState, id: u32, out: &mut Vec<OutboundCmd>) {
    let Some(pet) = s.npc_world.summons.get_mut(&id) else {
        return;
    };
    if pet.weapon.as_mut().and_then(|x| x.pending.take()).is_some() {
        let owner = pet.owner_char_id as u32;
        broadcast_to_npc_viewers(
            s,
            id,
            Some(owner),
            &encode_magic_skill_canceld(id as i32),
            out,
        );
    }
}

/// Run on the summon clock (wall milliseconds), independent of bot AI cadence.
pub(in crate::game_server) fn tick(
    w: &LoadedWorldData,
    s: &mut WorldState,
    id: u32,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let pet = &s.npc_world.summons[&id];
    let c = pet.weapon.as_ref().expect("summon has an equipped weapon").grant;
    let owner = pet.owner_char_id as u32;
    let Some(p) = pet.weapon.as_ref().expect("summon has an equipped weapon").pending else {
        return true;
    };
    if !may_target(s, id, p.target) || !can_cast(&effects::npc_impairments(s, id, now), false) {
        interrupt(s, id, out);
        return true;
    }
    if now < p.release {
        return true;
    }
    let Some((def, level)) = w
        .skill_def(c.shot)
        .and_then(|d| d.resolve_level_def(1).map(|v| (d, v)))
    else {
        return false;
    };
    if !in_reach(s, id, p.target, def.distance.saturating_add(500), now) {
        interrupt(s, id, out);
        return true;
    }
    let stats = &s.npc_world.npcs[&id].template;
    let defense = s.npc_world.siege_runtime.doors[&p.target].p_def.max(1) as f64;
    let damage = c4_calc_melee_damage(
        stats.p_atk,
        stats.p_atk_rnd,
        defense,
        false,
        false,
        level.power,
        1.,
        0.,
        0.5,
    )
    .round() as i32;
    let pkt = encode_magic_skill_launched(id as i32, c.shot as i32, 1, &[p.target as i32]);
    broadcast_to_npc_viewers(s, id, Some(owner), &pkt, out);
    apply_damage_to_door_with_pre_attack(s, id, p.target, damage, None, out);
    if let Some(weapon) = s
        .npc_world
        .summons
        .get_mut(&id)
        .and_then(|p| p.weapon.as_mut())
    {
        weapon.pending = None;
    }
    true
}

#[cfg(test)]
mod tests;
