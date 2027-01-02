//! Target only a named, visible, unaccompanied provider. No implicit
//! invitation, no redirect through the player's selected combat target.
use super::*;
use crate::game_server::{
    GameRuntime,
    bots::{buff_service, hot_bot_combat::nearby_healer, living_world::BotState},
};

pub(in crate::game_server::bots::companions) fn requested(line: &str) -> Option<Service> {
    let line = line.trim().trim_end_matches(['.', '!', '?']).trim_end();
    Some(
        match line
            .strip_suffix(" please")
            .or_else(|| line.strip_suffix(" пожалуйста"))
            .unwrap_or(line)
            .trim_end_matches(',')
        {
            "heal"
            | "heal me"
            | "patch me up"
            | "mend my wounds"
            | "restore my health"
            | "подлечи"
            | "подлечи меня"
            | "полечи"
            | "полечи меня"
            | "вылечи"
            | "вылечи меня"
            | "хил"
            | "хиль"
            | "хиль меня" => Service::Heal,
            "buff"
            | "buff me"
            | "buffs"
            | "buffs for me"
            | "quote buffs"
            | "bless me"
            | "баф"
            | "бафф"
            | "бафни"
            | "баффни"
            | "бафни меня"
            | "баффни меня"
            | "бафы"
            | "усиль меня" => Service::Buff,
            _ => return None,
        },
    )
}

pub(in crate::game_server::bots::companions) fn available(
    s: &WorldState,
    cid: u64,
    b: &BotState,
    kind: Service,
) -> bool {
    let Some(session) = s.sessions.get(&cid) else {
        return false;
    };
    let Some(player) = session.actor.as_ref() else {
        return false;
    };
    let l = &s.sim.living;
    if b.dead
        || b.phase != "hot"
        || b.karma > 0
        || b.hp <= 0.
        || b.errand.is_some()
        || s.char_to_conn.get(&player.char_id) != Some(&cid)
        || s.char_to_conn.contains_key(&b.id)
        || !session.known_bots.contains(&b.id)
        || !l.bot_visibility.is_tracked(b.id)
        || s.sim.parties.group_for_char(b.id).is_some()
        || l.changing_kit(b.id)
    {
        return false;
    }
    let (hostile, _, hostility) = super::super::social(s, cid, b);
    !hostile
        && hostility < 8.
        && match kind {
            Service::Heal => nearby_healer::healer(b),
            Service::Buff => buff_service::provider(b),
        }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server::bots::companions) fn apply(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
    kind: Service,
    out: &mut Vec<OutboundCmd>,
) -> Option<String> {
    let ru = dialogue::Language::new(&s.sim.config.bot_population.speech_language, text).russian;
    let l = &s.sim.living;
    if !matches!(channel, Channel::Tell | Channel::Local)
        || !l
            .by_id
            .get(&id)
            .is_some_and(|&i| available(s, cid, &l.bots[i], kind))
    {
        return Some(
            if ru {
                "Сейчас не могу помочь."
            } else {
                "I can't help right now."
            }
            .into(),
        );
    }
    match kind {
        Service::Buff => Some(buff_service::request_for(rt, s, cid, id, out)),
        Service::Heal => nearby_healer::heal(
            rt,
            s,
            cid,
            id,
            ru,
            |s, target| dialogue::Feedback::nearby(s, cid, id, target, channel, text),
            out,
        ),
    }
}

pub(super) fn direct(
    rt: &GameRuntime,
    s: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let l = &s.sim.living;
    let line = text.to_lowercase();
    let exact = requested(&line);
    let Some(kind) = exact.or_else(|| {
        let name = &l.bots[*l.by_id.get(&id)?].name;
        requested(super::polite_request(&line, name)?)
    }) else {
        return false;
    };
    if !l
        .by_id
        .get(&id)
        .is_some_and(|&i| available(s, cid, &l.bots[i], kind))
    {
        return false;
    }
    let session = s.sessions.get_mut(&cid).expect("active connection has a session");
    let player = session.actor.as_ref().expect("in-world session has an actor").char_id;
    session.bot_dialogue.current = None;
    if exact.is_none()
        && s.sim.inference.is_some()
        && dialogue::model::begin(&rt.world_data, s, cid, id, channel, text, true)
    {
        return true;
    }
    let reply = apply(rt, s, cid, id, channel, text, kind, out);
    record(s, id, player, Interaction::Chat);
    if let Some(line) = reply {
        deliver(s, cid, id, channel, text, Some(&line), out);
    }
    true
}
