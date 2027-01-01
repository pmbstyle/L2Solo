//! Target permission is deliberately stricter for splash damage and helpers
//! than for a leader choosing its next pull. Scans allocate no rosters.
use super::*;
use crate::game_server::bots::shared_hunt;

pub(super) fn free(s: &WorldState, id: i64, now: u64) -> bool {
    let l = &s.sim.living;
    let Some(&i) = l.by_id.get(&id) else {
        return false;
    };
    let b = &l.bots[i];
    b.phase == "hot"
        && b.activity == "hunting"
        && b.hp > 0.
        && !b.war_patrol()
        && b.errand.is_none()
        && !l.services.booked(id)
        && !s.char_to_conn.contains_key(&id)
        && (b.party_id.is_none() || l.hunting_party(id).is_some())
        && provocation::available(s, id, now)
        && live(s, id)
}

pub(super) fn same_team(s: &WorldState, ids: &[i64], party: Option<&str>) -> bool {
    let Some(&first) = ids.first() else {
        return false;
    };
    let l = &s.sim.living;
    if let Some(name) = party {
        ids.len() >= 2
            && l.hunting_party(first) == Some(ids)
            && ids.iter().all(|id| {
                l.by_id
                    .get(id)
                    .is_some_and(|&i| l.bots[i].party_id.as_deref() == Some(name))
            })
    } else {
        ids.len() == 1
            && l.by_id
                .get(&first)
                .is_some_and(|&i| l.bots[i].party_id.is_none())
    }
}

pub(in crate::game_server::bots::hot_bot_combat) fn rival(
    s: &WorldState,
    id: i64,
    npc: u32,
) -> bool {
    s.sim
        .living
        .bot_visibility
        .npc_claims
        .get(&npc)
        .is_some_and(|&other| !may_assist(s, id, other))
}

pub(in crate::game_server::bots::hot_bot_combat) fn allowed(
    s: &WorldState,
    id: i64,
    npc: u32,
    now: u64,
    select: bool,
) -> bool {
    let v = &s.sim.living.bot_visibility;
    let state = v.pve.get(&id).and_then(|p| p.dispute.as_deref());
    let soft = v.npc_claims.get(&npc).copied();
    let claim = owner(s, npc, now);
    if claim.is_some_and(|c| c.session.is_some() && !may_assist(s, id, c.owner)) {
        return false;
    }
    let Some(other) = claim.map(|c| c.owner).or(soft) else {
        return !state.is_some_and(|p| p.avoiding(s, npc, now) && !field::contact(s, npc, id));
    };
    if may_assist(s, id, other) || mob_engaged_by_party_human(s, npc, id) {
        return true;
    }
    // A pending approach cannot provoke a dispute. A real hit takes priority
    // over the first target reservation regardless of iteration order.
    let Some(claim) = claim else { return false };
    if !free(s, id, now) || !free(s, other, now) || !shared_hunt::ordinary(s, npc) {
        return false;
    }
    if field::contact(s, npc, id) {
        return true;
    }
    if let Some(p) = state {
        if let Some(allow) = p.permits(s, npc, claim, now) {
            return allow;
        }
        if p.avoiding(s, npc, now) {
            return false;
        }
    }
    select
        && s.sim
            .living
            .hunting_party(id)
            .is_none_or(|ids| ids.first() == Some(&id))
}
