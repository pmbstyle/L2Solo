//! Deterministic player speech when there is no remote dialogue provider.
//! Public requests require a visible addressee. A private message can reach a background hunter.
pub(super) mod nearby;
use super::dialogue::{self, Channel, deliver};
use super::orders::{Motion, Service};
use super::super::hot_bot_combat::arrival;
use super::{Interaction, WorldState, record};
use crate::game_server::{
    LoadedWorldData, OutboundCmd,
    party::{self, PartyRemovalReason},
};
use l2_bot_ai_planning_core::{
    dialogue_social_memory::speech_intent_text, party_companion_planning as js,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Intent {
    Hello,
    Insult,
    Move(Motion),
    Dismiss,
    Rest,
    Aid(Service),
    Status,
    Other,
}

fn classify(text: &str, name: &str, now: i64) -> Intent {
    let mut line = text.to_lowercase();
    for lang in ["pt", "es", "fr"] {
        let phrase = speech_intent_text(lang, &line, name);
        if phrase != line {
            line = phrase;
            break;
        }
    }
    let mut hello = false;
    for token in line
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
    {
        if matches!(
            token,
            "noob" | "idiot" | "stupid" | "trash" | "useless" | "suck" | "sucks"
        ) || [
            "дурак",
            "дура",
            "тупой",
            "тупая",
            "лох",
            "нуб",
            "мусор",
            "бесполезн",
        ]
        .iter()
        .any(|s| token.contains(s))
        {
            return Intent::Insult;
        }
        if token.starts_with("привет")
            || token == "hiya"
            || (token.starts_with("hi") && token.trim_end_matches('i') == "h")
            || (token.starts_with("hello") && token.trim_end_matches('o') == "hell")
            || token.trim_end_matches("ку").is_empty()
        {
            hello = true;
        }
    }
    if hello {
        return Intent::Hello;
    }
    let words: Vec<_> = line
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(name))
        .collect();
    let word = |need: &[&str]| words.iter().any(|s| need.contains(s));
    if word(&["regroup", "сбор", "собираемся", "соберитесь"]) {
        let radius = words.last().and_then(|s| s.parse::<f64>().ok());
        Intent::Move(Motion::Regroup {
            until: now.saturating_add(js::REGROUP_TTL_MS as i64),
            radius: js::clamp_regroup_radius(radius),
        })
    } else if word(&["follow", "помоги"])
        || line.contains("за мной")
        || line.contains("иди сюда")
        || line.contains("come here")
    {
        Intent::Move(Motion::Follow)
    } else if word(&[
        "hold",
        "stop",
        "wait",
        "stay",
        "стой",
        "стоять",
        "жди",
        "стоп",
    ]) {
        Intent::Move(Motion::Hold)
    } else if matches!(
        words.as_slice(),
        ["hunt" | "кач" | "качайся"] | ["go", "hunt"] | ["иди", "качайся"]
    ) {
        Intent::Move(Motion::Follow)
    } else if matches!(words.as_slice(),
        ["dismiss" | "отбой" | "уходи"] | ["leave", "party"] | ["выйди", "из", "группы" | "пати"]
    ) {
        Intent::Dismiss
    } else if matches!(words.as_slice(),
        ["rest" | "отдых" | "отдохни" | "отдыхай" | "присядь" | "сядь"] | ["sit", "down"]
    ) {
        Intent::Rest
    } else if word(&["heal", "хил", "хиль", "вылечи", "полечи"]) {
        Intent::Aid(Service::Heal)
    } else if word(&["buff", "баф", "бафф", "бафни", "баффни"]) {
        Intent::Aid(Service::Buff)
    } else if word(&["status", "статус", "уровень", "level", "лвл", "hp", "mp"]) {
        Intent::Status
    } else {
        Intent::Other
    }
}

pub(in crate::game_server) fn addressed(
    state: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) {
    respond(None, state, cid, id, Channel::Tell, text, true, out)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn respond(
    world: Option<&LoadedWorldData>,
    state: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
    commands: bool,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(session) = state.sessions.get_mut(&cid) else { return };
    session.bot_dialogue.current = None;
    let Some(actor) = session.actor.as_ref() else {
        return;
    };
    let player = actor.char_id;
    let now = state.epoch_now_ms();
    let Some(&idx) = state.sim.living.by_id.get(&id) else {
        return;
    };
    if commands && let Some(line) = dialogue::grounds::answer(state,cid,id,channel,text) {
        record(state,id,player,Interaction::Chat);
        deliver(state,cid,id,channel,text,Some(&line),out);
        return;
    }
    let bot = &state.sim.living.bots[idx];
    let intent = classify(text, &bot.name, now);
    let russ =
        dialogue::Language::new(&state.sim.config.bot_population.speech_language, text).russian;
    let visitor=commands && matches!(channel, Channel::Tell) && bot.phase=="cold"
        && arrival::remote::asked(text);
    if visitor && text.trim().eq_ignore_ascii_case(".come") {
        let answer=arrival::remote::start(state,cid,id,russ).unwrap_or(if russ {
            "Сейчас не могу подойти."
        }else{
            "I can't come over right now."
        });
        record(state,id,player,Interaction::Chat);
        deliver(state,cid,id,channel,text,Some(answer),out);
        return;
    }
    if commands && matches!(channel,Channel::Local|Channel::Tell)
        && bot.activity=="hunting" && bot.party_id.is_none()
        && let Some(req)=arrival::Request::parse(&named(&bot.name,text).unwrap_or(text).to_lowercase())
        && let Some(line)=arrival::request(state,cid,id,req,russ,out) {
        record(state,id,player,Interaction::Chat);
        deliver(state,cid,id,channel,text,Some(line),out);
        return;
    }
    if state.sim.inference.is_some()
        && (visitor || matches!(intent, Intent::Other | Intent::Hello))
        && let Some(world) = world
        && dialogue::model::begin(world, state, cid, id, channel, text, commands)
    {
        return;
    }
    let bot = &state.sim.living.bots[idx];
    if intent == Intent::Other
        || (!commands && matches!(intent, Intent::Move(_) | Intent::Dismiss | Intent::Rest | Intent::Aid(_)))
    {
        let reply = dialogue::reply(world, state, cid, bot, channel, text);
        record(state, id, player, Interaction::Chat);
        deliver(state, cid, id, channel, text, Some(&reply), out);
        return;
    }
    let say = |en, ru| if russ { ru } else { en };
    let group = state
        .sim
        .parties
        .group_for_char(id)
        .filter(|(_, g)| g.roster.contains(player))
        .map(|(pid, g)| (pid, g.roster.leader()));
    let directs = group.is_some_and(|(_, l)| l == player);
    let status = (intent == Intent::Status).then(|| {
        format!(
            "Lv. {}  {}  HP {:.0}/{:.0}  MP {:.0}/{:.0}  {}",
            bot.level,
            bot.role,
            bot.hp,
            bot.max_hp,
            bot.mp,
            bot.max_mp,
            dialogue::Language::new(&state.sim.config.bot_population.speech_language, text)
                .activity(&bot.activity)
        )
    });
    let dead = bot.dead;
    let pk = bot.activity == "pk_hunting";
    let trusted = bot.feelings_for(player, now).is_some_and(|f| f.trust >= 8.);
    record(
        state,
        id,
        player,
        if intent == Intent::Insult {
            Interaction::Insulted
        } else {
            Interaction::Chat
        },
    );
    let reply = match intent {
        Intent::Insult => say("That was uncalled for.", "Можно и повежливее."),
        Intent::Status => status.as_deref().expect("status intent has a response"),
        Intent::Hello if trusted => say(
            "Hey, good to see you again!",
            "Привет! Рад снова тебя видеть!",
        ),
        Intent::Hello => say("Hi! Ready to hunt?", "Привет! На охоту?"),
        Intent::Other => return,
        _ if dead => say("I need a resurrection.", "Меня бы воскресить."),
        _ if pk => say("I take no orders.", "Я не принимаю приказы."),
        Intent::Aid(kind) => match request_aid(state,cid,id,channel,text,kind) {
            Some(reason) => reason,
            None => return,
        },
        _ if !directs => say(
            "Only my party leader can give orders.",
            "Команды даёт лидер моей группы.",
        ),
        Intent::Rest => super::super::hot_bot_combat::rest::request(state,id,player,russ,out)
            .unwrap_or_else(|| say("I can't rest now.", "Сейчас не могу отдыхать.")),
        Intent::Move(motion) => {
            super::direct(state, id, player, motion);
            match motion {
                Motion::Follow => say("Following you again!", "Иду за тобой!"),
                Motion::Hold => say("Holding this position.", "Остаюсь здесь."),
                Motion::Regroup { .. } => say("On my way.", "Уже иду."),
            }
        }
        Intent::Dismiss => {
            let Some((pid, _)) = group else {
                return;
            };
            record(state, id, player, Interaction::PartyDismissed);
            party::remove_member_from_party(state, pid, id, PartyRemovalReason::Left, out);
            say("Returning to the hunt.", "Возвращаюсь на охоту.")
        }
    };
    deliver(state, cid, id, channel, text, Some(reply), out);
}

// A queued request speaks on release or refusal, never on submission.
pub(super) fn request_aid(
    state: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
    kind: Service,
) -> Option<&'static str> {
    let russ = dialogue::Language::new(&state.sim.config.bot_population.speech_language, text).russian;
    let say = |en, ru| if russ { ru } else { en };
    let player = state.sessions.get(&cid)?.actor.as_ref()?.char_id;
    let now = state.epoch_now_ms();
    let Some((_, group)) = state.sim.parties.group_for_char(id).filter(|(_, g)| g.roster.contains(player)) else {
        return Some(say("Invite me first.", "Сначала пригласи меня в группу."));
    };
    let leader = group.roster.leader();
    let idx = *state.sim.living.by_id.get(&id)?;
    let bot = &mut state.sim.living.bots[idx];
    let learned = bot.profile.as_ref().is_some_and(|p| match kind {
        Service::Heal => p.tactics.restores.iter().any(|s| !s.mana && !s.self_only),
        Service::Buff => p.tactics.buffs.iter().any(|s| !s.self_only),
    });
    if !learned {
        return Some(say("I haven't learned a suitable spell.", "Такого заклинания я пока не знаю."));
    }
    if state.hot_world.get_entity(player as u32).is_none_or(|s| {
        (s.x - bot.loc_x as f32).hypot(s.y - bot.loc_y as f32) > 900. || s.hp <= 0.
    }) {
        return Some(say("Get closer so I can cast.", "Подойди поближе."));
    }
    bot.buffs.review = 0;
    let response = dialogue::Feedback::begin(state, cid, id, player, channel, text);
    state.sim.living.bot_visibility.orders.request(id, leader, kind, player, now, response);
    None
}

pub(super) fn polite_request<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let line = text.trim().trim_end_matches(['?', '!', '.']).trim_end();
    let line = line
        .strip_prefix(&name.to_lowercase())
        .filter(|v| v.starts_with([' ', ',', ':']))
        .unwrap_or(line)
        .trim_start_matches([' ', ',', ':']);
    let stripped = [
        "can you ",
        "could you ",
        "would you ",
        "please ",
        "kindly ",
        "можешь ",
        "можете ",
        "прошу ",
        "будь добр ",
        "пожалуйста ",
    ]
    .into_iter()
    .find_map(|w| line.strip_prefix(w))?;
    let line = stripped
        .trim_start()
        .trim_start_matches("please ")
        .trim_start_matches("пожалуйста ");
    let line = line
        .strip_suffix(" please")
        .or_else(|| line.strip_suffix(" пожалуйста"))
        .unwrap_or(line);
    Some(line.trim_matches([',', ' ']))
}

pub(super) fn named<'a>(name: &str, text: &'a str) -> Option<&'a str> {
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || c == '@');
    let prefix = text.get(..name.len())?;
    if !prefix.eq_ignore_ascii_case(name) {
        return None;
    }
    let rest = &text[name.len()..];
    let separator = |c: char| c.is_whitespace() || matches!(c, ',' | ':' | '!');
    if !rest.starts_with(separator) {
        return None;
    }
    Some(rest.trim_start_matches(separator))
}

pub(in crate::game_server) fn direct_message(
    rt: &crate::game_server::GameRuntime,
    state: &mut WorldState,
    cid: u64,
    id: i64,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) {
    if let Some(answer)=super::bargain::handle(rt,state,cid,id,text) {
        if let Some(session) = state.sessions.get_mut(&cid) { session.bot_dialogue.current = None; }
        deliver(state,cid,id,Channel::Tell,text,Some(&answer),out);
        return;
    }
    message(rt, state, cid, id, Channel::Tell, text, out)
}

fn join_request(text: &str, name: &str) -> bool {
    let lower = text.to_lowercase();
    js::is_join_request(&lower)
        || ["pt", "es", "fr"].iter().any(|lang| {
            let phrase = speech_intent_text(lang, &lower, name);
            phrase != lower && js::is_join_request(&phrase)
        })
        || [
            "возьмите меня в пати",
            "можно в пати",
            "можно к вам в группу",
            "можно к вам в пати",
        ]
        .contains(&lower.trim_matches(|c: char| c.is_whitespace() || matches!(c, '?' | '!' | '.')))
}

pub(in crate::game_server) fn clan_chat(
    rt: &crate::game_server::GameRuntime,
    state: &mut WorldState,
    cid: u64,
    clan: i64,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) {
    if !state.sim.config.bot_population.clan_chat_enabled {
        return;
    }
    let join = join_request(text, "");
    let selection = dialogue::clan_route(state, cid, clan, text, join);
    if !join
        && state.sim.inference.is_some()
        && selection.is_none_or(|(_, clarify)| clarify)
        && dialogue::model::route::request(state, cid, Channel::Clan(clan), text, selection.is_some())
    {
        return;
    }
    let Some((id, clarify)) = selection else { return };
    let b = &state.sim.living.bots[state.sim.living.by_id[&id]];
    let channel = Channel::Clan(clan);
    let name_line = named(&b.name, text);
    let line = name_line.unwrap_or(text).trim();
    if clarify {
        let lang = dialogue::Language::new(&state.sim.config.bot_population.speech_language, text);
        let question = if lang.russian {
            "Кого именно ты зовёшь?"
        } else {
            "Who do you mean?"
        };
        deliver(state, cid, id, channel, text, Some(question), out);
    } else if join || name_line.is_some() && join_request(line, &b.name) {
        if let Some(session) = state.sessions.get_mut(&cid) { session.bot_dialogue.current = None; }
        let reply = party::command::takeover::answer(rt, state, cid, id, out);
        deliver(state, cid, id, channel, text, Some(reply), out);
    } else if !line.is_empty() {
        // No movement, healing or dismissal orders in clan chat.
        respond(
            Some(&rt.world_data),
            state,
            cid,
            id,
            channel,
            line,
            false,
            out,
        );
    }
}

fn message(
    rt: &crate::game_server::GameRuntime,
    state: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(&i) = state.sim.living.by_id.get(&id) else {
        return;
    };
    let name = &state.sim.living.bots[i].name;
    let join = join_request(text, name);
    if nearby::direct(rt, state, cid, id, channel, text, out) { return; }
    if party_request(rt, state, cid, id, channel, text, out) {
        return;
    }
    if join {
        if let Some(session) = state.sessions.get_mut(&cid) { session.bot_dialogue.current = None; }
        let reply = party::command::takeover::answer(rt, state, cid, id, out);
        deliver(state, cid, id, channel, text, Some(reply), out);
    } else {
        respond(
            Some(&rt.world_data),
            state,
            cid,
            id,
            channel,
            text,
            true,
            out,
        );
    }
}

pub(in crate::game_server) fn local(
    rt: &crate::game_server::GameRuntime,
    state: &mut WorldState,
    cid: u64,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(session) = state.sessions.get(&cid) else {
        return;
    };
    // An ordinary local line only needs one lookup, even in Giran.
    let Some(name) = text
        .trim_start_matches(|c: char| c.is_whitespace() || c == '@')
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | '!'))
        .next()
    else {
        return;
    };
    if let Some(id) = state.sim.living.named(name)
        && session.known_bots.contains(&id)
        && let Some(line) = named(name, text).filter(|s| !s.is_empty())
    {
        message(rt, state, cid, id, Channel::Local, line, out);
    }
}
fn party_request(
    rt: &crate::game_server::GameRuntime,
    state: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let ru = dialogue::Language::new(&state.sim.config.bot_population.speech_language, text).russian;
    let Some(line) = super::bargain::sale::command(rt, state, cid, id, text, ru, out)
        .or_else(|| crate::game_server::bots::living_world::delivery::command(rt, state, cid, id, text, ru))
        .or_else(|| crate::game_server::trade::companion::command(rt, state, cid, id, text, ru, out))
        .or_else(|| dialogue::candidates::answer(rt, state, cid, id, text, ru))
        .or_else(|| dialogue::gear::answer(rt, state, cid, id, text))
        .or_else(|| dialogue::policy::answer(rt, state, cid, id, text)) else {
        return false;
    };
    if let Some(session) = state.sessions.get_mut(&cid) {
        session.bot_dialogue.current = None;
    }
    deliver(state, cid, id, channel, text, Some(&line), out);
    true
}

pub(in crate::game_server) fn party_chat(
    rt: &crate::game_server::GameRuntime,
    state: &mut WorldState,
    cid: u64,
    ids: &[i64],
    leader: i64,
    text: &str,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(pid) = state.sessions.get(&cid).and_then(|s| s.party_id) else {
        return;
    };
    let channel = Channel::Party(pid);
    let Some(id) = ids
        .iter()
        .copied()
        .find(|id| state.sim.living.by_id.contains_key(id))
    else {
        return;
    };
    let command = text.trim().trim_start_matches('.').trim().to_lowercase();
    if matches!(
        command.as_str(),
        "follow" | "за мной" | "hold" | "stay" | "стоп" | "стоять" | "regroup" | "сбор"
    ) && state.char_to_conn.get(&leader) == Some(&cid)
        && let Intent::Move(motion) = classify(&command, "", state.epoch_now_ms())
    {
        // A direct group order supersedes a pending interpretation.
        if let Some(session) = state.sessions.get_mut(&cid) {
            session.bot_dialogue.current = None;
        }
        for &member in ids {
            super::direct(state, member, leader, motion);
        }
        let reply = match motion {
            Motion::Hold => "Holding position.",
            Motion::Follow => "Following.",
            Motion::Regroup { .. } => "Regrouping.",
        };
        deliver(state, cid, id, channel, text, Some(reply), out);
        return;
    }
    let Some((target, commands)) = dialogue::route(state, cid, ids, text) else {
        if state.sim.inference.is_some() {
            dialogue::model::route::request(state, cid, channel, text, false);
        }
        return;
    };
    let bot = &state.sim.living.bots[state.sim.living.by_id[&target]];
    let line = named(&bot.name, text).unwrap_or(text);
    if !line.trim().is_empty() {
        if commands && party_request(rt, state, cid, target, channel, line, out) {
            return;
        }
        respond(
            Some(&rt.world_data),
            state,
            cid,
            target,
            channel,
            line,
            commands,
            out,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multilingual_direct_speech_and_whole_names() {
        assert_eq!(named("Sol", "Solace hold"), None);
        assert_eq!(named("Sol", "@sol, за мной"), Some("за мной"));
        assert_eq!(classify("куку", "", 0), Intent::Hello);
        assert_eq!(classify("Hi, idiot", "", 0), Intent::Insult);
        assert_eq!(classify("healing potion", "", 0), Intent::Other);
        assert_eq!(classify("хиль меня", "", 0), Intent::Aid(Service::Heal));
        assert_eq!(classify("за мной", "", 0), Intent::Move(Motion::Follow));
        assert_eq!(classify("стой", "", 0), Intent::Move(Motion::Hold));
        assert_eq!(classify("go hunt", "", 0), Intent::Move(Motion::Follow));
        assert_eq!(classify("иди качайся", "", 0), Intent::Move(Motion::Follow));
        assert_eq!(classify("dismiss", "", 0), Intent::Dismiss);
        assert_eq!(classify("выйди из пати", "", 0), Intent::Dismiss);
        assert_eq!(classify("отдохни", "", 0), Intent::Rest);
        assert_eq!(classify("sit down", "", 0), Intent::Rest);
        assert_eq!(classify("don't rest", "", 0), Intent::Other);
        assert_eq!(
            classify(".regroup 500", "", 5),
            Intent::Move(Motion::Regroup {
                until: 20_005,
                radius: 150
            })
        );
    }
}
