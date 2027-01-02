//! BotRemoteChat.come_to_player is a short visit, not a party admission.
//! Bind it to the speaker's current body and let the existing interest
//! pass publish the actor. Store only the need to walk home on restart.
use super::*;
use crate::game_server::bots::companions::{invite, panel};
use l2_bot_ai_core::dialogue_policy::party_is_arrival_request;

pub(in crate::game_server::bots) fn asked(text: &str) -> bool {
    let line = text.trim();
    line.eq_ignore_ascii_case(".come") || party_is_arrival_request(line)
}

pub(in crate::game_server::bots) fn available(s: &WorldState, cid: u64, id: i64) -> bool {
    let Some(session) = s.sessions.get(&cid) else {
        return false;
    };
    let Some(actor) = session.actor.as_ref() else {
        return false;
    };
    let Ok(b) = invite::check(s, id, None) else {
        return false;
    };
    let l = &s.sim.living;
    session.phase == ConnPhase::InWorld
        && session.active_trade.is_none()
        && session.private_store.is_none()
        && session.buff_offer.is_none()
        && s.char_to_conn.get(&actor.char_id) == Some(&cid)
        && s.hot_world
            .get_entity(actor.char_id as u32)
            .is_some_and(|a| a.hp > 0. && a.flags & FLAG_ALIVE != 0)
        && b.phase == "cold"
        && b.activity == "hunting"
        && b.profile.is_some()
        && b.karma == 0
        && !b.dispatched()
        && !b.on_ambition()
        && b.errand.is_none()
        && b.kill_progress == 0.
        && !b.hunt.as_ref().is_some_and(|m| m.engaged())
        && !l.bot_visibility.is_tracked(id)
        && !l.changing_kit(id)
        && !b
            .extra_stats
            .get("earning")
            .is_some_and(|r| r["command"] == true)
        && companions::availability(s, cid, b, false).is_ok()
}

pub(in crate::game_server::bots) fn start(
    s: &mut WorldState,
    cid: u64,
    id: i64,
    ru: bool,
) -> Option<&'static str> {
    if !available(s, cid, id) {
        return None;
    }
    let session = &s.sessions[&cid];
    let player = session.actor.as_ref()?.char_id;
    let order = Order {
        player,
        cid,
        identity: std::sync::Arc::clone(&session.bot_dialogue.body),
        request: Request::Come,
        route: Approach::remote(chatter::clock(s).max(0) as u64),
        goal: None,
    };
    let now = s.epoch_now_ms();
    let offset = 50 + (hash64(id as u64) % 90) as i32;
    let at = panel::stand_near(s, player, offset)?;
    let l = &mut s.sim.living;
    let b = &mut l.bots[l.by_id[&id]];
    if !b.publish_hunter(now) {
        return None;
    }
    (b.loc_x, b.loc_y, b.loc_z) = at;
    (b.target_x, b.target_y, b.target_z) = at;
    b.move_from = at;
    b.move_progress_loc = at;
    b.route.clear();
    b.extra_stats.insert("nativeChatVisit".into(), true.into());
    let mut p = BotPveState::default();
    p.chat = Some(Box::new(order));
    l.bot_visibility.pve.insert(id, p);
    l.link_snapshot(id);
    l.revision = l.revision.wrapping_add(1);
    Some(if ru {
        "Подойду. Подожду тебя минуту."
    } else {
        "Coming over. I'll wait a minute."
    })
}
