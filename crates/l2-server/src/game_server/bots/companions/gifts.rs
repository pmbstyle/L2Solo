//! Companion gifts use the bot's actual stock. A quotation never removes an
//! object. A trade locks the bot out of stock management and the final debit
//! is validated again after settling any older inventory deltas.
use super::*;
use crate::game_server::bots::{chatter, living_world::economy};
use serde_json::json;

const WINDOW: i64 = 60 * 60 * 1000;
const MAX_UNITS: i64 = 5000;
const KEY: &str = "nativeGiftBudget";

pub(in crate::game_server) fn now(s: &WorldState) -> i64 {
    // Simulated world acceleration must not multiply the hourly allowance.
    s.sim.epoch_origin_ms.saturating_add(chatter::clock(s))
}

pub(in crate::game_server) fn authorized(s: &WorldState, cid: u64, player: i64, id: i64) -> bool {
    let Some(session) = s.sessions.get(&cid) else {
        return false;
    };
    let Some(&index) = s.sim.living.by_id.get(&id) else {
        return false;
    };
    let b = &s.sim.living.bots[index];
    b.activity == "party_companion"
        && b.phase == "hot"
        && !s.sim.living.changing_kit(id)
        && b.bag.upgrade.is_none()
        && b.bag.unseals.is_empty()
        && !b.dead
        && !s.char_to_conn.contains_key(&id)
        && s.char_to_conn.get(&player) == Some(&cid)
        && s.sim
            .parties
            .group_for_char(id)
            .is_some_and(|(pid, group)| {
                session.party_id == Some(pid) && group.roster.leader() == player
            })
}

pub(in crate::game_server::bots) fn transferable(
    b: &crate::game_server::bots::living_world::BotState,
    item: u32,
    object: Option<i64>,
) -> bool {
    !economy::order_protected(b, item)
        && !b.commissions.iter().any(|(key, claimed)| {
            *key == item && (object.is_none() || claimed.is_none() || *claimed == object)
        })
        && !b
            .extra_stats
            .get("inventory")
            .and_then(|m| m.get(item.to_string()))
            .is_some_and(|r| r["reserved"] == true || r["quest"] == true)
}

pub(in crate::game_server) fn available(
    s: &WorldState,
    id: i64,
    object: i64,
    item: u32,
    count: i64,
) -> bool {
    let Some(&index) = s.sim.living.by_id.get(&id) else {
        return false;
    };
    let b = &s.sim.living.bots[index];
    if item == 57 {
        return count > 0 && b.adena >= count.saturating_add(crate::persistence::COMPANION_TRADE_RESERVE);
    }
    if count < 1 || !transferable(b, item, Some(object)) || b.spare(item) < count {
        return false;
    }
    b.profile.as_ref().is_some_and(|p| {
        p.kit
            .items
            .iter()
            .any(|it| it.id == object && it.self_id == item && !it.equipped && it.amount >= count)
    })
}

/// JS charges only positive changes to a line. Cancelling or lowering an
/// offer cannot be used to refill this window or bypass the cap by relogging.
pub(in crate::game_server) fn reserve(s: &mut WorldState, id: i64, delta: i64) -> bool {
    let at = now(s);
    let l = &mut s.sim.living;
    let Some(&index) = l.by_id.get(&id) else {
        return false;
    };
    let b = &mut l.bots[index];
    let (start, used) = b
        .extra_stats
        .get(KEY)
        .and_then(|r| Some((r["start"].as_i64()?, r["used"].as_i64()?)))
        .filter(|&(start, _)| (0..WINDOW).contains(&at.saturating_sub(start)))
        .unwrap_or((at, 0));
    let Some(next) = used.max(0).checked_add(delta) else {
        return false;
    };
    if delta < 0 || next > MAX_UNITS {
        return false;
    }
    if delta > 0 {
        b.extra_stats
            .insert(KEY.into(), json!({"start":start,"used":next}));
    }
    true
}
