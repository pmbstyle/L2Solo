//! Explicit companion rest uses the hot combat clock. Keep a paid cast,
//! a raid, a shop and the alliance healer in control of their own actor.
use super::*;
#[cfg(test)]
mod tests;
use l2_c4_protocol::game_responses::encode_change_wait_type;
use l2_hot_world_core::FLAG_SEATED;

pub(super) fn posture(s: &mut WorldState, id: i64, sit: bool, out: &mut Vec<OutboundCmd>) {
    let Some(snap) = s.hot_world.get_entity(id as u32) else {
        return;
    };
    if (snap.flags & FLAG_SEATED != 0) == sit {
        return;
    }
    let flags = if sit {
        snap.flags | FLAG_SEATED
    } else {
        snap.flags & !FLAG_SEATED
    };
    s.hot_world.set_flags(id as u32, flags);
    let (x, y, z) = support::point(&snap);
    let pkt = encode_change_wait_type(id as i32, i32::from(!sit), x, y, z);
    broadcast_bot_packet_in_state(s, id, &pkt, out);
}

fn owns(s: &WorldState, id: i64, leader: i64) -> bool {
    s.sim
        .parties
        .group_for_char(id)
        .is_some_and(|(_, g)| g.roster.leader() == leader)
        && s.char_to_conn.contains_key(&leader)
}

pub(in crate::game_server::bots) fn request(
    s: &mut WorldState,
    id: i64,
    leader: i64,
    ru: bool,
    out: &mut Vec<OutboundCmd>,
) -> Option<&'static str> {
    let now = s.epoch_now_ms().max(0) as u64;
    let l = &s.sim.living;
    let v = &l.bot_visibility;
    let b = &l.bots[*l.by_id.get(&id)?];
    let snap = s.hot_world.get_entity(id as u32)?;
    if !owns(s, id, leader)
        || !v.is_tracked(id)
        || b.activity != "party_companion"
        || b.phase != "hot"
        || b.dead
        || b.karma > 0
        || b.errand.is_some()
        || b.dispatched()
        || s.char_to_conn.contains_key(&id)
        || snap.flags & FLAG_ALIVE == 0
        || snap.hp <= 0.
        || !b.buffs.can_attack(now)
        || !b.buffs.available(super::super::recovery::ACTION_LOCK, now)
        || v.defending(id)
        || v.is_retaliating(id)
        || v.party_raids.order(id).is_some()
        || v.party_loot.walking(id)
        || l.siege.commanded(id)
        || l.services.booked(id)
        || v.pve.get(&id).is_some_and(|p| {
            p.casting() || p.under_attack || p.protecting_leader() || p.dispute.is_some()
        })
    {
        return None;
    }
    let (hp, mp) = (f64::from(snap.hp), f64::from(snap.mp));
    let mana = b.profile.as_ref()?.tactics.rest_mana;
    // BotAgentTools.rest shortcuts an already-recovered companion before
    // RestingState takes ownership. A melee follower can ignore missing MP.
    let ready = hp >= b.max_hp.max(1.) * 0.95 && (!mana || mp >= b.max_mp.max(1.) * 0.95);
    let (x, y, z) = support::point(&snap);
    super::super::companions::direct(
        s,
        id,
        leader,
        super::super::companions::orders::Motion::Follow,
    );
    emit_stop_move_if_moving(s, id, x, y, z, 0, now, out);
    let p = s.sim.living.bot_visibility.pve.entry(id).or_default();
    p.clear_target();
    if !ready && p.rest_leader != Some(leader) {
        p.last_regen_ms = now;
        p.last_regen_broadcast_ms = now;
        p.last_rest_status = Some((hp.round() as i32, mp.round() as i32));
    }
    p.rest_leader = (!ready).then_some(leader);
    p.resting = !ready;
    posture(s, id, !ready, out);
    Some(match (ready, ru) {
        (true, false) => "Already recovered.",
        (true, true) => "Уже восстановился.",
        (false, false) => "Resting here.",
        (false, true) => "Отдыхаю здесь.",
    })
}

/// Check interruptions before the tether or a support action can take
/// movement. Only a resting actor pays for the extra target lookup.
pub(super) fn interrupt(
    w: &LoadedWorldData,
    s: &mut WorldState,
    id: i64,
    now: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let v = &s.sim.living.bot_visibility;
    let Some(p) = v
        .pve
        .get(&id)
        .filter(|p| p.rest_leader.is_some() || arrival::resting(p))
    else {
        return false;
    };
    let companion = s
        .sim
        .living
        .by_id
        .get(&id)
        .is_some_and(|&i| s.sim.living.bots[i].activity == "party_companion");
    let wake = !p.resting
        || p.under_attack
        || v.defending(id)
        || v.is_retaliating(id)
        || v.party_raids.order(id).is_some_and(|o| !o.recovering())
        || p.rest_leader
            .is_some_and(|leader| !companion || !owns(s, id, leader))
        || (companion
            && party_human_anchor_pos(s, id).is_some_and(|(_, lx, ly, _, _)| {
                s.hot_world.get_entity(id as u32).is_some_and(|b| {
                    let (x, y, z) = (b.x as f64, b.y as f64, b.z as f64);
                    distance_2d(x, y, lx, ly) > COMPANION_TETHER_DIST
                        || party_huntable_target(
                            w,
                            s,
                            id,
                            id as u32,
                            x,
                            y,
                            z,
                            Some((lx, ly)),
                            None,
                            now,
                        )
                        .is_some()
                })
            }));
    if wake {
        let p = s.sim.living.bot_visibility.pve.get_mut(&id).expect("visible bot has PvE state");
        p.resting = false;
        p.rest_leader = None;
        arrival::finish_rest(p);
        posture(s, id, false, out);
    }
    wake
}
