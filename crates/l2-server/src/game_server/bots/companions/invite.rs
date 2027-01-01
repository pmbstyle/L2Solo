//! Claim a resident bot for the player's roster under the world lock. There
//! is no delayed "success" callback that could outlive the requesting session.
use super::{WorldState, availability};
use crate::game_server::{
    GameRuntime,
    bots::{self, bot_visibility, living_world},
};

pub(in crate::game_server) fn eligible(
    runtime: &GameRuntime,
    state: &WorldState,
    conn: u64,
    id: i64,
    clan: Option<i64>,
) -> Result<String, &'static str> {
    let b = check(state, id, clan)?;
    let own = clan.is_some();
    if own
        && !runtime.store.lock().ok().is_some_and(|db| {
            state
                .sessions
                .get(&conn)
                .and_then(|sess| sess.actor.as_ref())
                .is_some_and(|a| {
                    a.clan_id == b.clan_id
                        && db.leads_clan(a.char_id, b.clan_id).unwrap_or(false)
                        && db.belongs_to_clan(id, b.clan_id).unwrap_or(false)
                })
        })
    {
        return Err("Clan membership changed.");
    }
    availability(state, conn, b, own)?;
    Ok(b.name.clone())
}

/// A preview cannot close a shop. Only prepare an eligible member after
/// capacity and live leadership have been checked under the world lock.
pub(in crate::game_server) fn claim(
    rt: &GameRuntime,
    s: &mut WorldState,
    conn: u64,
    id: i64,
    clan: Option<i64>,
) -> Result<String, &'static str> {
    let name = eligible(rt, s, conn, id, clan)?;
    let l = &s.sim.living;
    let i = l.by_id[&id];
    if l.bots[i].afk_shop.is_some() {
        let commander = s
            .sessions
            .get(&conn)
            .and_then(|v| v.actor.as_ref())
            .ok_or("Clan leader required.")?
            .char_id;
        let now = s.epoch_now_ms();
        s.sim.living.recall_trader(&rt.store, i, commander, now)?;
    }
    Ok(name)
}

pub(in crate::game_server) fn check(
    state: &WorldState,
    id: i64,
    clan: Option<i64>,
) -> Result<&living_world::BotState, &'static str> {
    screen(state, id, clan, None)
}

/// Only a validated handoff can claim a member from another autonomous
/// party without the leader's clan privileges.
pub(in crate::game_server) fn screen<'a>(
    state: &'a WorldState,
    id: i64,
    clan: Option<i64>,
    handoff: Option<&str>,
) -> Result<&'a living_world::BotState, &'static str> {
    let b = available_actor(state, id, false, clan.is_some() && handoff.is_none())?;
    let l = &state.sim.living;
    let own = clan.is_some_and(|clan| clan > 0 && b.clan_id == clan);
    if clan.is_some() && !own {
        return Err("Choose a bot from your clan.");
    }
    if let Some(p) = handoff {
        if b.party_id.as_deref() != Some(p) || l.hunting_party(id).is_none() {
            return Err("Party changed.");
        }
    } else if b.party_id.is_some() && (!own || l.hunting_party(id).is_none()) {
        return Err("Already grouped.");
    }
    Ok(b)
}

pub(in crate::game_server::bots) fn loanable(
    state: &WorldState,
    id: i64,
) -> Result<&living_world::BotState, &'static str> {
    available_actor(state, id, true, false)
}

pub(in crate::game_server::bots) fn static_service(b: &living_world::BotState) -> bool {
    b.afk_shop.as_ref().is_some_and(|s| s.city.is_some())
        || b.extra_stats
            .get("nativeCityStore")
            .is_some_and(|s| s["name"].is_string())
        || b.extra_stats.get("staticService").and_then(|v| v.as_bool()) == Some(true)
        || ["craftStationId", "stationTrader", "craftShop"]
            .iter()
            .any(|k| {
                b.extra_stats
                    .get(*k)
                    .is_some_and(|v| !v.is_null() && v != false)
            })
}

fn available_actor(
    state: &WorldState,
    id: i64,
    loan: bool,
    recall: bool,
) -> Result<&living_world::BotState, &'static str> {
    let l = &state.sim.living;
    let &i = l.by_id.get(&id).ok_or("That bot is unavailable.")?;
    let b = &l.bots[i];
    if state.char_to_conn.contains_key(&id)
        || state.sim.parties.group_for_char(id).is_some()
        || b.activity == "party_companion"
    {
        return Err("That character is already in a party.");
    }
    if b.dead
        || b.hp <= 0.
        || state
            .hot_world
            .get_entity(id as u32)
            .is_some_and(|s| s.hp <= 0.)
    {
        return Err("That character is dead.");
    }
    let trader = recall
        && b.activity == "merchant"
        && b.afk_shop
            .as_ref()
            .is_some_and(|a| a.city.is_none() && matches!(a.store_type, 1 | 3));
    if static_service(b)
        || !trader
            && (b.afk_shop.is_some()
                || b.merchant_title.is_some()
                || bot_visibility::bot_store_state(b).is_some())
        || (l.services.booked(id) && !(recall && l.services.background_pair(id)))
        || state.sessions.values().any(|s| {
            s.active_trade
                .as_ref()
                .is_some_and(|t| t.partner_char_id == id)
        })
    {
        return Err("That character is trading.");
    }
    if b.clan_duty()
        || b.war_patrol()
        || b.observing_raid.is_some()
        || (b.errand.is_some() && !loan && !recall)
        || l.bot_visibility.is_retaliating(id)
        || l.bot_visibility.must_finish(id)
        || !(trader
            || matches!(
                b.activity.as_str(),
                "hunting" | "resting" | "idle" | "town" | "traveling"
            )
            || loan && b.activity == living_world::const_party::WAITING)
    {
        return Err("That character is busy.");
    }
    Ok(b)
}

pub(in crate::game_server) fn activate(
    state: &mut WorldState,
    id: i64,
    out: &mut Vec<crate::game_server::OutboundCmd>,
) {
    bots::buff_service::interrupt_background(state, id, out);
    let now = state.epoch_now_ms();
    let l = &mut state.sim.living;
    let i = l.by_id[&id];
    l.cancel_personal_trip(i, now);
    if let Some(members) = l.hunting_party(id).map(<[_]>::to_vec) {
        for member in members {
            l.link_snapshot(member)
        }
        l.detach_bot_from_party(i);
    }
    living_world::reset_bot_resolve_window(&mut l.bots[i], now);
    l.bots[i].extra_stats.remove("nativeChatVisit");
    l.bot_visibility.pve.remove(&id);
    l.bot_visibility.field_orders.remove(&id);
    l.bot_visibility.invalidate_view(id);
    l.bot_visibility.orders.forget(id);
    bots::activate_party_companion(l, id, now);
    l.link_snapshot(id);
}
pub(in crate::game_server) fn stop_loot(l: &mut living_world::LivingWorld, party: u64) {
    l.bot_visibility.party_loot.pause(party);
}

pub(in crate::game_server) fn target(state: &WorldState, id: i64) -> Option<u32> {
    state.sim.living.bot_visibility.pve.get(&id)?.target_npc_id
}
