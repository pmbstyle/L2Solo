//! A model may select a speaker for an ambiguous group line. It never
//! grants command privileges, nor can it widen the candidate list.
use super::*;
use crate::game_server::bots::companions::speech;
use l2_bot_ai_core::dialogue_policy::{RouterCandidateIn, RouterTurnIn, router_build_prompt};
use l2_bot_travel_core::party_dialogue::is_group_address;

pub(in crate::game_server) struct Selection {
    pub(in crate::game_server::bots) audit: Audit,
    pub(in crate::game_server::bots) cid: u64,
    player: i64,
    channel: Channel,
    token: Arc<()>,
    candidates: Vec<(i64, String)>,
    text: String,
    clarify: bool,
}

fn schema(group: &str) -> Value {
    json!({"type":"object","properties":{
        "route":{"type":"string","enum":["bot",group,"clarify","none"]},
        "botId":{"type":["integer","null"]},
        "intent":{"type":"string","maxLength":80},
        "confidence":{"type":"number","minimum":0,"maximum":1},
        "reason":{"type":"string","maxLength":240}
    },"required":["route","botId","intent","confidence","reason"],"additionalProperties":false})
}
fn valid(v: &Value) -> bool {
    let route = v["route"].as_str();
    v.as_object()
        .is_some_and(|o| o.len() == 5 && o.contains_key("botId"))
        && matches!(route, Some("bot" | "party" | "clan" | "clarify" | "none"))
        && (v["botId"].is_null() && route != Some("bot")
            || v["botId"].as_i64().is_some_and(|id| id > 0))
        && v["confidence"]
            .as_f64()
            .is_some_and(|v| (0.0..=1.).contains(&v))
        && v["intent"]
            .as_str()
            .is_some_and(|v| v.chars().count() <= 80)
        && v["reason"]
            .as_str()
            .is_some_and(|v| v.chars().count() <= 240)
}
pub(in crate::game_server::bots::companions) fn request(
    s: &mut WorldState,
    cid: u64,
    channel: Channel,
    text: &str,
    clarify: bool,
) -> bool {
    if text.is_empty()
        || text.chars().count() > MAX_TURN_TEXT_CHARS
        || text.starts_with(['.', '/'])
        || js::matches_world_command(text)
    {
        return false;
    }
    let Some(gw) = s.sim.inference.as_ref() else {
        return false;
    };
    if gw.active().any(|w| w.connection() == Some(cid)) {
        return false;
    }
    let Some(session) = s.sessions.get(&cid) else {
        return false;
    };
    let Some(actor) = session.actor.as_ref() else {
        return false;
    };
    let (channel_name, members) = match channel {
        Channel::Clan(c) => ("clan_chat", s.sim.living.chatter.members(c)),
        Channel::Party(p) => (
            "party_chat",
            s.sim.parties.members_of(p).unwrap_or_default(),
        ),
        _ => return false,
    };
    let pool: Vec<_> = members
        .iter()
        .filter_map(|&id| allowed(s, cid, id, channel))
        .take(40)
        .map(|b| RouterCandidateIn {
            id_num: Some(b.id as f64),
            id_str: Some(b.id.to_string()),
            name: b.name.clone(),
            role: b.role.clone(),
            companion: b.activity == "party_companion",
        })
        .collect();
    let targets: Vec<_> = pool
        .iter()
        .filter_map(|r| Some((r.id_str.as_ref()?.parse::<i64>().ok()?, r.name.clone())))
        .collect();
    let Some(&(bot, _)) = targets.first() else {
        return false;
    };
    let mut turns = Vec::new();
    for t in session
        .bot_dialogue
        .recent(actor.char_id, channel, s.epoch_now_ms())
        .take(3)
    {
        let Some((_, name)) = targets.iter().find(|(id, _)| *id == t.bot) else {
            continue;
        };
        turns.push(RouterTurnIn {
            role: "bot".into(),
            bot_id: Some(t.bot.to_string()),
            name: Some(name.clone()),
            channel: channel_name.into(),
            text: t.answer.clone(),
        });
        turns.push(RouterTurnIn {
            role: "player".into(),
            bot_id: None,
            name: Some(actor.name.clone()),
            channel: channel_name.into(),
            text: t.question.clone(),
        });
    }
    turns.reverse();
    let prompt = router_build_prompt(text, Some(channel_name), &turns, &pool);
    let payload = json!({"message":prompt.message,"channel":prompt.channel,
        "candidates":prompt.cards.iter().map(|c|json!({"id":c.id_num.map(|v|v as i64),"name":c.name,"role":c.role,"companion":c.companion,"lastSpoke":c.last_spoke})).collect::<Vec<_>>(),
        "recentTurns":prompt.recent_turns.iter().map(|t|json!({"role":t.role,"botId":t.bot_id,"name":t.name,"text":t.text})).collect::<Vec<_>>()});
    let token = Arc::new(());
    let event = if channel_name == "clan_chat" {
        "clan_chat_route"
    } else {
        "party_chat_route"
    };
    let job = Selection {
        audit: gw.report(
            bot,
            Some(actor.char_id),
            event,
            channel_name,
            s.epoch_now_ms(),
            true,
        ),
        cid,
        player: actor.char_id,
        channel,
        token: std::sync::Arc::clone(&token),
        candidates: targets,
        text: text.into(),
        clarify,
    };
    let r = Request {
        bot,
        event,
        router: true,
        messages: vec![
            json!({"role":"system","content":prompt.system_prompt}),
            json!({"role":"user","content":payload.to_string()}),
        ],
        schema: schema(&prompt.group),
        tokens: 512,
    };
    if s.sim
        .inference
        .as_mut()
        .expect("inference is enabled for this job")
        .submit(r, Work::Route(Box::new(job)), valid)
        .is_err()
    {
        return false;
    }
    s.sessions
        .get_mut(&cid)
        .expect("active connection has a session")
        .bot_dialogue
        .current = Some(token);
    true
}

pub(in crate::game_server::bots) fn finish(
    w: &LoadedWorldData,
    s: &mut WorldState,
    j: Box<Selection>,
    data: Option<Value>,
    out: &mut Vec<OutboundCmd>,
) {
    let now = s.epoch_now_ms();
    let outcome = if data.is_some() {
        "success"
    } else {
        "fallback"
    };
    s.sim.living.record_model_turn(j.audit.finish(now, outcome));
    let Some(session) = s.sessions.get_mut(&j.cid) else {
        return;
    };
    if !session
        .actor
        .as_ref()
        .is_some_and(|p| p.char_id == j.player)
        || !session
            .bot_dialogue
            .current
            .as_ref()
            .is_some_and(|v| Arc::ptr_eq(v, &j.token))
    {
        return;
    }
    session.bot_dialogue.current = None;
    let selected = data.as_ref().and_then(|v| v["botId"].as_i64());
    let route = data.as_ref().and_then(|v| v["route"].as_str());
    let mut clarify = false;
    let pick = match route {
        Some("bot") => {
            let target = j.candidates.iter().find(|(id, _)| Some(*id) == selected);
            if target.is_none() {
                clarify = true;
            }
            target.or_else(|| j.candidates.first())
        }
        Some("clarify") => {
            clarify = true;
            j.candidates.first()
        }
        Some("party") if matches!(j.channel, Channel::Party(_)) => j.candidates.first(),
        Some("clan") if matches!(j.channel, Channel::Clan(_)) => j.candidates.first(),
        Some("none") if data.as_ref().and_then(|v| v["intent"].as_str()) == Some("ambiguous") => {
            clarify = true;
            j.candidates.first()
        }
        None if j.clarify || is_group_address(&j.text) => {
            clarify = j.clarify;
            j.candidates.first()
        }
        _ => return,
    };
    let Some((id, name)) = pick else { return };
    if allowed(s, j.cid, *id, j.channel).is_none_or(|b| b.name != *name) {
        return;
    }
    if clarify {
        let lang = Language::new(&s.sim.config.bot_population.speech_language, &j.text);
        let reply = if lang.russian {
            "Кого именно ты зовёшь?"
        } else {
            "Who do you mean?"
        };
        deliver(s, j.cid, *id, j.channel, &j.text, Some(reply), out);
    } else {
        speech::respond(Some(w), s, j.cid, *id, j.channel, &j.text, false, out);
    }
}
