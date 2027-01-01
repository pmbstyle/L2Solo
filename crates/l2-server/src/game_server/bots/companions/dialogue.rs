//! A bounded per-connection dialogue window. Keep the routing cache out of
//! the population. The only durable data is the actual delivered exchange.
use super::{BotState, WorldState};
use crate::game_server::{CHAT_TELL, LoadedWorldData, OutboundCmd, party, queue_send};
use l2_bot_ai_core::dialogue_policy::chat_text_split_for_tell;
use l2_bot_ai_planning_core::dialogue_social_memory as js;
use l2_bot_travel_core::party_dialogue::{
    ACTIVE_RESPONDER_TTL_MS, MAX_RECENT_TURNS, MAX_TURN_TEXT_CHARS,
};
use l2_c4_protocol::game_responses::encode_speak;
use std::{collections::HashMap, sync::LazyLock};
mod knowledge;
pub(super) mod grounds;

/// A menu must never accept a choice that was truncated at the C4 tell
/// limit. A long translated name can push a final entry onto a fourth line.
fn append_choice(line: &mut String, entry: std::fmt::Arguments<'_>) -> bool {
    use l2_bot_ai_core::dialogue_policy::DEFAULT_MAX_LINES;
    use std::fmt::Write;
    let start = line.len();
    let _ = line.write_fmt(entry);
    let count = chat_text_split_for_tell(line, None, Some((DEFAULT_MAX_LINES + 1) as f64)).len();
    if count > DEFAULT_MAX_LINES {
        line.truncate(start);
        return false;
    }
    true
}
pub(super) mod gear;
pub(super) mod candidates;
pub(super) mod policy;
pub(in crate::game_server::bots) mod model;
pub(super) use knowledge::reply;
mod results;
pub(in crate::game_server::bots) use results::{Feedback, raid_line};
pub(in crate::game_server) use results::{Notice, announce};
mod routing;
use crate::game_server::bots::chatter;
pub(super) use routing::{clan_route, route};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Channel {
    Tell,
    Local,
    Party(u64),
    Clan(i64),
}

impl Channel {
    fn key(self) -> &'static str {
        match self {
            Self::Tell => "client_tell",
            Self::Local => "local",
            Self::Party(_) => "party",
            Self::Clan(_) => "clan_chat",
        }
    }
}

#[derive(Debug)]
struct Turn {
    player: i64,
    bot: i64,
    at: i64,
    channel: Channel,
    question: String,
    answer: String,
}

#[derive(Debug, Default)]
pub(in crate::game_server) struct Session {
    // Eight recent addressed questions, shared by all channels. No world or
    // item references can survive a handoff to a new owner or a new actor.
    pub(in crate::game_server::bots) body: std::sync::Arc<()>,
    turns: std::collections::VecDeque<Turn>,
    pub(super) current: Option<std::sync::Arc<()>>,
    chatter: results::Chatter,
    gear: Option<gear::Menu>,
    fields: Option<crate::game_server::bots::living_world::FieldOffer>,
    pub(super) quote: Option<super::bargain::Quote>,
    pub(super) sale: Option<Box<super::bargain::sale::Reservation>>,
}
impl Session {
    pub(in crate::game_server::bots) fn expired_sale(&self, s:&WorldState, cid:u64) -> bool {
        self.sale.as_deref().is_some_and(|q| !q.live(s,cid))
    }
    pub(in crate::game_server::bots) fn forget_sale(&mut self) {
        self.sale = None;
    }
    pub(in crate::game_server) fn reserved(&self, now: i64) -> Option<i64> {
        self.sale.as_deref()?.reserved(now)
    }

    fn recent(&self, player: i64, channel: Channel, now: i64) -> impl Iterator<Item = &Turn> {
        self.turns.iter().rev().filter(move |t| {
            t.player == player
                && t.channel == channel
                && (0..=ACTIVE_RESPONDER_TTL_MS as i64).contains(&now.saturating_sub(t.at))
        })
    }

    fn remember(&mut self, t: Turn) {
        if self.turns.len() == MAX_RECENT_TURNS {
            self.turns.pop_front();
        }
        self.turns.push_back(t);
    }
}

type Catalog = HashMap<String, String>;
macro_rules! catalog {
    ($lang:literal) => {{
        static LINES: LazyLock<Catalog> = LazyLock::new(|| {
            serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../data/Bot/Speech/",
                $lang,
                ".json"
            )))
            .expect("validated bot speech catalog")
        });
        Some(&*LINES)
    }};
}

#[derive(Debug, Clone, Copy)]
pub(in crate::game_server::bots) struct Language {
    lines: Option<&'static Catalog>,
    pub(in crate::game_server::bots) russian: bool,
}
impl Language {
    pub(in crate::game_server::bots) fn new(language: &str, input: &str) -> Self {
        let lines = match language {
            "pt" => catalog!("pt"),
            "es" => catalog!("es"),
            "fr" => catalog!("fr"),
            _ => None,
        };
        Self {
            lines,
            russian: language == "ru"
                || input
                    .chars()
                    .any(|c| ('А'..='я').contains(&c) || matches!(c, 'Ё' | 'ё')),
        }
    }
    pub(super) fn activity(self, activity: &str) -> String {
        let key = match activity {
            "party_companion" => "following",
            "ambition" => "on a clan mission",
            "const_wait" => "waiting for my party",
            "raid" => "raiding",
            "town" => "in town",
            other => other,
        };
        if self.russian {
            return match key {
                "following" => "помогаю группе",
                "hunting" => "охочусь",
                "resting" => "отдыхаю",
                "shopping" => "закупаюсь",
                "traveling" => "в пути",
                "pk_hunting" => "охочусь на игроков",
                "on a clan mission" => "выполняю задание клана",
                "waiting for my party" => "жду группу",
                "raiding" => "в рейде",
                "in town" => "в городе",
                _ => "занят",
            }
            .into();
        }
        let value = self.translate(key);
        if key == "following" && value == key {
            "helping my party".into()
        } else {
            value.replace('_', " ")
        }
    }

    pub(in crate::game_server::bots) fn translate<'a>(self, line: &'a str) -> &'a str {
        self.lines
            .and_then(|t| t.get(line))
            .map_or(line, String::as_str)
    }
    pub(in crate::game_server::bots) fn fill(self, line: &str, args: &[String]) -> String {
        js::format_speech_template(self.translate(line), args)
    }
    fn segments(self, chunks: Vec<js::ReplySegment>) -> String {
        chunks
            .into_iter()
            .map(|seg| {
                seg.literal.unwrap_or_else(|| {
                    self.fill(seg.template.as_deref().unwrap_or_default(), &seg.args)
                })
            })
            .collect()
    }
}

/// Only record the lines actually sent. Private answers never go to a
/// third party, including when there is no longer a party to reply to.
pub(super) fn deliver(
    state: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
    answer: Option<&str>,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(session) = state.sessions.get(&cid) else {
        return;
    };
    let Some(player) = session.actor.as_ref().map(|a| a.char_id) else {
        return;
    };
    let Some(&index) = state.sim.living.by_id.get(&id) else {
        return;
    };
    let now = state.epoch_now_ms();
    let clan = if let Channel::Clan(clan) = channel {
        if !chatter::listener(state, cid, clan) {
            return;
        }
        Some((clan, session.actor.as_ref().expect("in-world session has an actor").name.clone()))
    } else {
        None
    };
    let party = matches!(channel,Channel::Party(pid) if session.party_id == Some(pid));
    let sent = answer.and_then(|line| {
        let lang = Language::new(&state.sim.config.bot_population.speech_language, text);
        let lines = chat_text_split_for_tell(lang.translate(line), None, None);
        if lines.is_empty() {
            return None;
        }
        if let Some((clan, _)) = &clan {
            return chatter::send(state, *clan, id, &lines, out).then(|| lines.join(" "));
        }
        let name = state.sim.living.bots[index].name.clone();
        for line in &lines {
            if party {
                let packet = encode_speak(id as i32, party::CHAT_PARTY, &name, line);
                if party::relay_bot_reply(state, id, player, &packet, out) {
                    continue;
                }
            }
            let packet = encode_speak(id as i32, CHAT_TELL, &name, line);
            queue_send(&mut state.sessions, cid, &packet, out);
        }
        Some(lines.join(" "))
    });
    if sent.is_some() {
        let chat_now = chatter::clock(state);
        state.sim.living.chatter.addressed(id, chat_now);
    }
    if sent.is_some()
        && let Some(s) = state.sessions.get_mut(&cid)
    {
        s.bot_dialogue.current = None;
        s.bot_dialogue.remember(Turn {
            answer: sent.as_deref().unwrap_or_default().chars().take(MAX_TURN_TEXT_CHARS).collect(),
            player,
            bot: id,
            at: now,
            channel,
            question: text.chars().take(MAX_TURN_TEXT_CHARS).collect(),
        });
    }
    let l = &mut state.sim.living;
    if let Some((clan, player_name)) = clan {
        if let Some(reply) = sent.as_deref()
            && let Some(pair) = crate::persistence::bot_chat::Exchange::new(
                player,
                id,
                channel.key(),
                text,
                Some(reply),
                now,
            )
        {
            let turn = pair.in_clan(clan, &player_name, &l.bots[index].name, text, reply);
            l.enqueue_dialogue(turn, false);
        }
        return;
    }
    l.record_dialogue(player, id, channel.key(), text, sent.as_deref(), now);
}

#[cfg(test)]
pub(in crate::game_server::bots) mod tests;
