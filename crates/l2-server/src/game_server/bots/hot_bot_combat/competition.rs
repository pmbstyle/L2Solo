//! An intention helps squad mates pick the same target. Actual ownership
//! starts only with an accepted swing or hostile cast, including a miss.
//! Extra hits and servitor damage use the same admission path.
use super::*;
use crate::game_server::bots::bot_visibility::threats::provocation;
mod access;
mod decision;
mod march;
mod runtime;

pub(super) use access::{allowed, rival};
pub(in crate::game_server::bots) use march::Team;
pub(super) use march::{Pause, tick};
pub(super) use runtime::before_attack;

/// Capture even an add which just acquired a victim and has not hit yet.
/// Build once per combat frame, never per party or per retreat step.
pub(super) fn mark_incoming(s: &mut WorldState) {
    let v = &mut s.sim.living.bot_visibility;
    for npc in &s.npc_world.active_combat_npcs {
        if let Some(target) = s
            .npc_world
            .npcs
            .get(npc)
            .filter(|n| !n.dead)
            .and_then(|n| n.combat)
            && let Some(p) = v.pve.get_mut(&i64::from(target.target_id))
        {
            p.under_attack = true;
        }
    }
}

const CLAIM_MS: u64 = 15_000;
const REACT_MS: u64 = 120_000;

#[derive(Clone, Copy, Debug)]
struct Claim {
    owner: i64,
    session: Option<u64>,
    at: u64,
    sequence: u64,
    remembered: bool,
    considered: bool,
}

#[derive(Default, Debug, Clone)]
pub(in crate::game_server) struct Claims {
    sequence: u64,
    by_npc: std::collections::HashMap<u32, Claim>,
}
impl Claims {
    pub(in crate::game_server) fn remove(&mut self, npc: u32) {
        self.by_npc.remove(&npc);
    }
}

fn live(s: &WorldState, id: i64) -> bool {
    s.hot_world
        .get_entity(id as u32)
        .is_some_and(|t| t.flags & FLAG_ALIVE != 0 && t.hp > 0.)
}

fn owner(s: &WorldState, npc: u32, now: u64) -> Option<Claim> {
    let c = s.npc_world.hunt_claims.by_npc.get(&npc)?;
    if now.saturating_sub(c.at) > CLAIM_MS
        || c.session != s.char_to_conn.get(&c.owner).copied()
        || (c.session.is_none() && !s.sim.living.bot_visibility.is_tracked(c.owner))
        || !live(s, c.owner)
    {
        return None;
    }
    Some(*c)
}

pub(in crate::game_server) fn accepted(
    world: Option<&LoadedWorldData>,
    s: &mut WorldState,
    source: u32,
    npc: u32,
) {
    if s.sim.living.bots.is_empty() || !super::super::shared_hunt::ordinary(s, npc) {
        return;
    }
    let id = s
        .npc_world
        .summons
        .get(&source)
        .map_or(i64::from(source), |v| v.owner_char_id as i64);
    if id == i64::from(npc) || !live(s, id) || !live(s, i64::from(npc)) {
        return;
    }
    let session = s.char_to_conn.get(&id).copied();
    if session.is_none() && !s.sim.living.bot_visibility.is_tracked(id) {
        return;
    }
    let now = s.epoch_now_ms().max(0) as u64;
    let Some(c) = owner(s, npc, now) else {
        let claims = &mut s.npc_world.hunt_claims;
        claims.sequence = claims.sequence.wrapping_add(1);
        claims.by_npc.insert(
            npc,
            Claim {
                owner: id,
                session,
                at: now,
                sequence: claims.sequence,
                remembered: false,
                considered: false,
            },
        );
        s.sim.living.work.hot_claims += 1;
        return;
    };
    if c.owner == id {
        if let Some(claim) = s.npc_world.hunt_claims.by_npc.get_mut(&npc) {
            claim.at = now;
        }
        return;
    }
    if c.session.is_some()
        || (c.remembered && (c.considered || session.is_none()))
        || may_assist(s, c.owner, id)
    {
        return;
    }
    let l = &s.sim.living;
    let Some(&slot) = l.by_id.get(&c.owner) else {
        return;
    };
    let b = &l.bots[slot];
    let Some(pve) = l.bot_visibility.pve.get(&c.owner) else {
        return;
    };
    if pve.target_npc_id != Some(npc)
        || !matches!(
            b.activity.as_str(),
            "hunting" | "following" | "party_companion"
        )
        || b.observing_raid.is_some()
        || b.merchant_title.is_some()
        || b.afk_shop.is_some()
        || b.clan_duty()
    {
        return;
    }
    let Some(a) = s.hot_world.get_entity(c.owner as u32) else {
        return;
    };
    let Some(t) = s.hot_world.get_entity(id as u32) else {
        return;
    };
    if (a.x - t.x).hypot(a.y - t.y).hypot(a.z - t.z) > 900. {
        return;
    }
    let muted = pve.next_complaint > now;
    let human = session.is_some();
    let consider = !c.considered && provocation::may_complain(world, s, c.owner, id, now);
    let claim = s
        .npc_world
        .hunt_claims
        .by_npc
        .get_mut(&npc)
        .expect("claim was checked for this NPC");
    claim.considered |= consider;
    claim.remembered = true;
    if consider && !muted {
        s.sim
            .living
            .bot_visibility
            .pve
            .get_mut(&c.owner)
            .expect("visible bot has PvE state")
            .next_complaint = now.saturating_add(REACT_MS);
        provocation::complain(world, s, c.owner, id, npc, now);
    }
    if !c.remembered {
        let clan = if let Some(conn) = session {
            s.sessions
                .get(&conn)
                .and_then(|s| s.actor.as_ref())
                .map_or(0, |p| p.clan_id as i64)
        } else {
            s.sim
                .living
                .by_id
                .get(&id)
                .map_or(0, |&i| s.sim.living.bots[i].clan_id)
        };
        s.sim
            .living
            .mob_incident(slot, id, human, clan, &s.sim.player_clan_wars, now as i64);
    }
}

#[cfg(test)]
mod integration;
#[cfg(test)]
mod tests;
