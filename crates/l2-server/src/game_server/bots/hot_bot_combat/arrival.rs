//! A visible hunter can approach a speaker without becoming a follower.
//! Attach work to the tracked body. Only active orders own any path state.
//! Never interrupt a cast already paid for or charge restock until departure.
use super::*;
use crate::game_server::bots::{chatter, companions, living_world::hash64};
use l2_bot_ai_core::arrival::{Approach, Step};
pub(in crate::game_server::bots) mod remote;
mod request;
pub(in crate::game_server::bots) use request::Request;
#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(super) struct Order {
    cid: u64,
    player: i64,
    identity: Arc<()>,
    request: Request,
    route: Approach,
    goal: Option<motion::Point>,
}

fn target(s: &WorldState, cid: u64, player: i64, id: i64, visitor: bool) -> Option<motion::Point> {
    let session = s.sessions.get(&cid)?;
    if session.phase != ConnPhase::InWorld
        || session.actor.as_ref()?.char_id != player
        || s.char_to_conn.get(&player) != Some(&cid)
        || !visitor && !session.known_bots.contains(&id)
        || session.active_trade.is_some()
        || session.buff_offer.is_some()
    {
        return None;
    }
    let p = s.hot_world.get_entity(u32::try_from(player).ok()?)?;
    (p.hp > 0. && p.flags & FLAG_ALIVE != 0).then(|| support::point(&p))
}

fn body(s: &WorldState, id: i64, aid: bool) -> Option<usize> {
    let l = &s.sim.living;
    let slot = *l.by_id.get(&id)?;
    let b = &l.bots[slot];
    let v = &l.bot_visibility;
    ((b.activity == "hunting" || aid && matches!(b.activity.as_str(), "idle" | "town"))
        && b.phase == "hot"
        && b.hp > 0.
        && !b.dead
        && b.karma == 0
        && b.party_id.is_none()
        && b.errand.is_none()
        && b.afk_shop.is_none()
        && b.merchant_title.is_none()
        && !b.war_patrol()
        && !b.clan_duty()
        && !b.on_ambition()
        && b.observing_raid.is_none()
        && !b.dispatched()
        && !s.char_to_conn.contains_key(&id)
        && v.is_tracked(id)
        && !v.defending(id)
        && !v.is_retaliating(id)
        && !v.field_orders.contains_key(&id)
        && !v.collections.contains_key(&id)
        && !l.services.booked(id)
        && !l.siege.commanded(id)
        && !l.is_trading(id)
        && !l.changing_kit(id)
        && s.sim.parties.group_for_char(id).is_none())
    .then_some(slot)
}

fn identity(s: &WorldState, cid: u64, id: i64, aid: bool) -> Option<(i64, usize)> {
    let slot = body(s, id, aid)?;
    let session = s.sessions.get(&cid)?;
    let player = session.actor.as_ref()?.char_id;
    target(s, cid, player, id, false)?;
    let l = &s.sim.living;
    let b = &l.bots[slot];
    let (hostile, _, hostility) = companions::social(s, cid, b);
    if hostile
        || hostility >= 8.
        || b.extra_stats.get("earning").is_some_and(|r| {
            r["command"] == true
                && r["by"]
                    .as_i64()
                    .is_some_and(|owner| owner > 0 && owner != player)
        })
    {
        return None;
    }
    let p = l.bot_visibility.pve.get(&id);
    if p.and_then(|p| p.chat.as_ref()).is_some_and(|o| {
        o.player != player || o.cid != cid || !Arc::ptr_eq(&o.identity, &session.bot_dialogue.body)
    }) {
        return None;
    }
    Some((player, slot))
}

pub(in crate::game_server::bots) fn can_request(s: &WorldState, cid: u64, id: i64) -> bool {
    identity(s, cid, id, false).is_some()
}

pub(super) fn can_aid(s: &WorldState, cid: u64, id: i64) -> bool {
    identity(s, cid, id, true).is_some()
}

/// A stopped visitor can quote buffs to the person already waiting for
/// them. The trade takes over movement until settlement or cancellation.
pub(in crate::game_server::bots) fn serving(s: &WorldState, id: i64, player: i64) -> bool {
    let v = &s.sim.living.bot_visibility;
    let Some(p) = v.pve.get(&id) else {
        return false;
    };
    let Some(o) = p.chat.as_ref() else {
        return false;
    };
    o.player == player
        && matches!(o.request, Request::Come | Request::Hold)
        && s.sessions
            .get(&o.cid)
            .is_some_and(|a| Arc::ptr_eq(&a.bot_dialogue.body, &o.identity))
        && !p.resting
        && !p.engaged()
        && !p.under_attack
        && p.dispute.is_none()
        && !v.collections.contains_key(&id)
        && !v.field_orders.contains_key(&id)
}

fn stop(s: &mut WorldState, id: i64, now: u64, out: &mut Vec<OutboundCmd>) {
    if let Some(p) = s.sim.living.bot_visibility.pve.get_mut(&id) {
        p.journey = None;
    }
    if let Some(snap) = s.hot_world.get_entity(id as u32) {
        let (x, y, z) = support::point(&snap);
        emit_stop_move_if_moving(s, id, x, y, z, 0, now, out);
    }
}

pub(in crate::game_server::bots) fn request(
    s: &mut WorldState,
    cid: u64,
    id: i64,
    req: Request,
    ru: bool,
    out: &mut Vec<OutboundCmd>,
) -> Option<&'static str> {
    let (player, slot) = identity(s, cid, id, false)?;
    let say = |en: &'static str, rus: &'static str| if ru { rus } else { en };
    let now = s.epoch_now_ms().max(0) as u64;
    let b = &s.sim.living.bots[slot];
    let snap = s.hot_world.get_entity(id as u32)?;
    if snap.flags & FLAG_ALIVE == 0 || snap.hp <= 0. {
        return None;
    }
    let busy = s
        .sim
        .living
        .bot_visibility
        .pve
        .get(&id)
        .is_some_and(|p| p.engaged() || p.under_attack || p.dispute.is_some())
        || !b.buffs.can_attack(now)
        || !b.buffs.available(super::super::recovery::ACTION_LOCK, now);
    // An addressed follow-up must not reset or extend a remote visit.
    let route = s
        .sim
        .living
        .bot_visibility
        .pve
        .get(&id)
        .and_then(|p| p.chat.as_ref())
        .map(|q| q.route)
        .filter(Approach::timed)
        .unwrap_or_else(Approach::visible);
    let order = Box::new(Order {
        cid,
        player,
        identity: std::sync::Arc::clone(&s.sessions[&cid].bot_dialogue.body),
        request: req,
        route,
        goal: None,
    });
    if busy {
        if req != Request::Shop {
            return Some(say(
                "I can't stop mid-fight.",
                "Не могу остановиться посреди боя.",
            ));
        }
        s.sim.living.bot_visibility.pve.entry(id).or_default().chat = Some(order);
        return Some(say(
            "I'll restock after the fight.",
            "За припасами пойду после боя.",
        ));
    }
    let (hp, mp) = (f64::from(snap.hp), f64::from(snap.mp));
    let ready = hp >= b.max_hp.max(1.) * 0.95 && mp >= b.max_mp.max(1.) * 0.95;
    stop(s, id, now, out);
    let p = s.sim.living.bot_visibility.pve.entry(id).or_default();
    p.clear_target();
    p.chat = None;
    p.resting = false;
    p.rest_leader = None;
    if req == Request::Rest && !ready {
        p.chat = Some(order);
        p.resting = true;
        p.last_regen_ms = now;
        p.last_regen_broadcast_ms = now;
        p.last_rest_status = Some((hp.round() as i32, mp.round() as i32));
        rest::posture(s, id, true, out);
        return Some(say("Resting here.", "Отдыхаю здесь."));
    }
    rest::posture(s, id, false, out);
    Some(match req {
        Request::Hunt => say("Returning to the hunt.", "Возвращаюсь на охоту."),
        Request::Rest => say("Already recovered.", "Уже восстановился."),
        Request::Shop => {
            if s.sim.living.requested_restock(id, now as i64) {
                say("Heading to town for supplies.", "Иду в город за припасами.")
            } else {
                say("I can't restock now.", "Сейчас не могу пополнить запасы.")
            }
        }
        Request::Come | Request::Hold => {
            s.sim.living.bot_visibility.pve.get_mut(&id)?.chat = Some(order);
            if req == Request::Hold {
                say("Holding this position.", "Остаюсь здесь.")
            } else {
                say(
                    "Coming closer. Invite me for party follow.",
                    "Подойду. Для следования пригласи меня в группу.",
                )
            }
        }
    })
}

pub(super) fn tick(
    s: &mut WorldState,
    id: i64,
    actor: &BotPveActorSnap,
    now: u64,
    attacked: bool,
    budget: &mut BotPveBudget,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(mut order) = s
        .sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .and_then(|p| p.chat.take())
    else {
        return false;
    };
    let p = &s.sim.living.bot_visibility.pve[&id];
    let here = target(s, order.cid, order.player, id, order.route.timed())
        .filter(|_| Arc::ptr_eq(&s.sessions[&order.cid].bot_dialogue.body, &order.identity));
    let slot = body(s, id, false);
    let visiting = order.route.timed();
    let expired = visiting && order.route.expired(chatter::clock(s).max(0) as u64);
    let attacked = attacked || p.under_attack;
    if slot.is_none() || here.is_none() || expired || attacked && order.request != Request::Shop {
        if order.request == Request::Rest {
            s.sim
                .living
                .bot_visibility
                .pve
                .get_mut(&id)
                .expect("visible bot has PvE state")
                .resting = false;
            rest::posture(s, id, false, out);
        }
        if order.request == Request::Come {
            stop(s, id, now, out);
        }
        if visiting
            && !attacked
            && !s.sim.living.bot_visibility.must_finish(id)
            && !s.sim.living.is_trading(id)
            && let Some(i) = slot
        {
            return s.sim.living.bots[i].finish_visit(now as i64);
        }
        return false;
    }
    let slot = slot.expect("arrival slot was checked");
    let (px, py, pz) = here.expect("arrival position was checked");
    let mut handled = false;
    match order.request {
        Request::Hunt => return false,
        Request::Rest => {
            if !p.resting {
                rest::posture(s, id, false, out);
                return false;
            }
        }
        Request::Shop => {
            if !p.engaged()
                && !attacked
                && !p.under_attack
                && s.sim.living.bots[slot].buffs.can_move(now)
            {
                stop(s, id, now, out);
                rest::posture(s, id, false, out);
                if s.sim.living.requested_restock(id, now as i64) {
                    let p = s
                        .sim
                        .living
                        .bot_visibility
                        .pve
                        .get_mut(&id)
                        .expect("visible bot has PvE state");
                    p.resting = false;
                    return true;
                }
                return false;
            }
        }
        Request::Hold => handled = true,
        Request::Come => {
            let Some(bot) = s.hot_world.get_entity(id as u32) else {
                return false;
            };
            let d = distance_2d(
                f64::from(bot.x),
                f64::from(bot.y),
                f64::from(px),
                f64::from(py),
            );
            let at = chatter::clock(s).max(0) as u64;
            match order.route.advance(at, true, false, d) {
                Step::Expired | Step::Arrived => {
                    stop(s, id, now, out);
                    if order.route.timed() {
                        s.sim.living.bots[slot].finish_visit(now as i64);
                    }
                    return true;
                }
                Step::Dead => return false,
                Step::Hold => {
                    if order.goal.take().is_some() {
                        stop(s, id, now, out);
                    }
                }
                Step::Retarget => {
                    let h = hash64(id as u64 ^ at);
                    order.goal = Some((
                        px.saturating_add((h % 161) as i32 - 80),
                        py.saturating_add(((h >> 32) % 161) as i32 - 80),
                        pz,
                    ));
                }
                Step::Continue => {}
            }
            if let Some(goal) = order.goal
                && s.sim.living.bots[slot].buffs.can_move(now)
            {
                field::walk(s, id, actor, goal, field::Intent::Follow, now, budget, out);
            }
            handled = true;
        }
    }
    s.sim
        .living
        .bot_visibility
        .pve
        .get_mut(&id)
        .expect("visible bot has PvE state")
        .chat = Some(order);
    handled
}

pub(super) fn resting(p: &BotPveState) -> bool {
    p.chat
        .as_deref()
        .is_some_and(|o| o.request == Request::Rest)
}

pub(super) fn finish_rest(p: &mut BotPveState) -> bool {
    if resting(p) {
        p.chat = None;
        return true;
    }
    false
}
