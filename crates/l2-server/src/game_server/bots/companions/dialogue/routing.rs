//! Use the JS-derived address rules over the actual player roster. Never
//! offer a background bot from a different party as a fallback speaker.
use super::super::orders::Pull;
use super::*;
use l2_bot_travel_core::party_dialogue as policy;

pub(in crate::game_server::bots::companions) fn route(
    state: &WorldState,
    cid: u64,
    members: &[i64],
    text: &str,
) -> Option<(i64, bool)> {
    let channel = Channel::Party(state.sessions.get(&cid)?.party_id?);
    let (id, commands, _) = choose(state, cid, members, channel, text, false)?;
    Some((id, commands))
}

/// Return the speaker id and whether ambiguous addressing needs clarification.
/// Keep the player's selection useful for a join request without making a
/// selected bot answer every message between real clan members.
pub(in crate::game_server::bots::companions) fn clan_route(
    state: &WorldState,
    cid: u64,
    clan: i64,
    text: &str,
    join: bool,
) -> Option<(i64, bool)> {
    let members = state.sim.living.chatter.members(clan);
    if members.is_empty() || !chatter::listener(state, cid, clan) {
        return None;
    }
    let (id, _, clarify) = choose(state, cid, members, Channel::Clan(clan), text, join)?;
    Some((id, clarify))
}

fn choose(
    state: &WorldState,
    cid: u64,
    members: &[i64],
    channel: Channel,
    text: &str,
    join: bool,
) -> Option<(i64, bool, bool)> {
    let s = state.sessions.get(&cid)?;
    let me = s.actor.as_ref()?.char_id;
    let clan = matches!(channel, Channel::Clan(_));
    let pos = (clan && join)
        .then(|| state.hot_world.get_entity(me as u32))
        .flatten();
    let now = state.epoch_now_ms();
    let previous = s.bot_dialogue.recent(me, channel, now).next();
    let prev = previous.map(|t| t.bot.to_string());
    let l = &state.sim.living;
    let bots: Vec<_> = members
        .iter()
        .filter_map(|id| {
            let b = &l.bots[*l.by_id.get(id)?];
            if let Channel::Clan(c) = channel {
                return chatter::speaker(state, b, c).then_some(b);
            }
            (!state.char_to_conn.contains_key(id)).then_some(b)
        })
        .collect();
    if bots.is_empty() {
        return None;
    }
    let candidates: Vec<_> = bots
        .iter()
        .map(|b| policy::RouteCandidate {
            id_num: b.id as f64,
            id_str: b.id.to_string(),
            addr_id_key: b.id.to_string(),
            name: b.name.clone(),
            role: b.role.to_lowercase(),
            puller: l.bot_visibility.orders.rules(b.id).pull == Pull::Member(b.id),
            companion: !clan,
            selected: join && s.target_id == Some(b.id as i32),
            pending_interaction: false,
            has_party_membership: !clan || l.hunting_party(b.id).is_some(),
            distance: pos.as_ref().map_or(0., |p| {
                (f64::from(p.x) - f64::from(b.loc_x)).hypot(f64::from(p.y) - f64::from(b.loc_y))
            }),
        })
        .collect();
    let choice = policy::select_route(&policy::SelectRouteInput {
        text,
        kind: f64::from(if clan {
            policy::CLAN_CHANNEL_KIND
        } else {
            party::CHAT_PARTY
        }),
        now: now as f64,
        allow_spokesperson_fallback: false,
        is_join_request: join,
        spokesperson_id: None,
        in_flight_bot_id: None,
        previous_id: prev.as_deref(),
        previous_at: previous.map_or(0., |t| t.at as f64),
        candidates: &candidates,
    });
    if let Some(i) = choice.candidate_index {
        // Fuzzy matches and continuations may answer questions but may not
        // dismiss a member or change movement orders.
        let may_command = choice.match_type == Some("role")
            || super::super::speech::named(&bots[i].name, text).is_some();
        let clarify = clan && join && !may_command && choice.match_type != Some("party_join");
        return Some((bots[i].id, may_command, clarify));
    }
    if clan && choice.status == "ambiguous" {
        let i = choice.match_indices.as_ref()?.first()?;
        return Some((bots[*i].id, false, true));
    }
    if choice.status == "needs_router" && (join || policy::is_group_address(text)) {
        return Some((bots[0].id, false, false));
    }
    None
}
