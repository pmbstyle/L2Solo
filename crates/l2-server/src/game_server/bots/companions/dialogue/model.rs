//! Small, cancellable dialogue turns over immutable snapshots. A turn
//! can make at most two distinct reads. Only a delivered line becomes
//! conversation history. Ordinary orders use the native party handlers.
use super::super::{Interaction, record, social};
use super::*;
use crate::game_server::bots::inference::{Request, Work};
use l2_bot_ai_core::dialogue_policy::dialogue_style;
use serde_json::{Value, json};
use std::sync::Arc;
mod catalog;
pub(in crate::game_server::bots) use catalog::Catalog;
mod decision;
mod read;
pub(in crate::game_server::bots) mod route;
mod tools;
use crate::persistence::bot_chat::inference::Audit;
use decision::Decision;

type Signature = (String, String, String, u32, u16);

pub(in crate::game_server) struct Utterance {
    pub(in crate::game_server::bots) audit: Audit,
    pub(in crate::game_server::bots) cid: u64,
    player: i64,
    bot: i64,
    channel: Channel,
    token: Arc<()>,
    name: String,
    question: String,
    messages: Vec<Value>,
    seen: Vec<Signature>,
    rounds: u8,
    answer_only: bool,
    fallback: String,
    orders: Option<tools::Menu>,
}

fn allowed(state: &WorldState, cid: u64, id: i64, channel: Channel) -> Option<&BotState> {
    let session = state.sessions.get(&cid)?;
    let player = session.actor.as_ref()?.char_id;
    let l = &state.sim.living;
    let bot = l.bots.get(*l.by_id.get(&id)?)?;
    if state.char_to_conn.contains_key(&id)
        || state.char_to_conn.get(&player) != Some(&cid)
        || bot.dead
        || bot.hp <= 0.
    {
        return None;
    }
    let (hostile, _, hostility) = social(state, cid, bot);
    if hostile || hostility >= 8. {
        return None;
    }
    let can_receive = match channel {
        Channel::Tell => true,
        Channel::Local => session.known_bots.contains(&id),
        Channel::Party(p) => {
            session.party_id == Some(p)
                && state
                    .sim
                    .parties
                    .members_of(p)
                    .is_some_and(|m| m.contains(&id) && m.contains(&player))
        }
        Channel::Clan(c) => {
            state.sim.config.bot_population.clan_chat_enabled
                && chatter::listener(state, cid, c)
                && chatter::speaker(state, bot, c)
        }
    };
    can_receive.then_some(bot)
}
impl Channel {
    fn event(self) -> &'static str {
        match self {
            Channel::Tell => "bot_remote_chat",
            Channel::Local => "bot_local_chat",
            Channel::Party(_) => "bot_party_chat",
            Channel::Clan(_) => "bot_clan_chat",
        }
    }
}
impl Utterance {
    fn current<'a>(&self, state: &'a WorldState) -> Option<&'a BotState> {
        let session = state.sessions.get(&self.cid)?;
        if session.actor.as_ref()?.char_id != self.player
            || !Arc::ptr_eq(session.bot_dialogue.current.as_ref()?, &self.token)
        {
            return None;
        }
        let b = allowed(state, self.cid, self.bot, self.channel)?;
        (b.name == self.name).then_some(b)
    }

    fn push_read(
        &mut self,
        world: &LoadedWorldData,
        state: &WorldState,
        b: &BotState,
        d: &Decision,
    ) {
        let key = d.signature();
        let result = if self.seen.contains(&key) {
            json!({"ok":false,"reason":"already_read_use_previous_result"})
        } else {
            self.seen.push(key);
            read::resolve(world, state, b, self, d)
        };
        let args = json!({"action":d.action,"topic":d.topic,"query":d.query,"entityId":d.entity_id,"page":d.page});
        self.messages
            .push(json!({"role":"assistant","content":args.to_string()}));
        let payload = json!({"serverToolResult":result,"instruction":"Use only the recorded counts and outcomes. Missing facts are unknown."});
        self.messages
            .push(json!({"role":"user","content":payload.to_string()}));
    }
    fn send(mut self: Box<Self>, state: &mut WorldState) -> Result<(), Box<Self>> {
        let Some(g) = state.sim.inference.as_mut() else {
            return Err(self);
        };
        let can_read = !self.answer_only && self.seen.len() < 2 && self.rounds < 3;
        // Only the first response may select a game action. Tool output
        // cannot turn a later answer or follow-up read into a command.
        if self.rounds > 0 || !can_read {
            self.orders = None;
        }
        let valid = if self.orders.is_some() {
            decision::with_order
        } else if can_read {
            decision::valid
        } else {
            decision::final_reply
        };
        self.rounds += 1;
        let r = Request {
            bot: self.bot,
            event: self.channel.event(),
            router: false,
            messages: self.messages.clone(),
            schema: decision::schema(can_read, self.orders.as_ref()),
            tokens: 320,
        };
        match g.submit(r, Work::Dialogue(self), valid) {
            Ok(()) => Ok(()),
            Err(Work::Dialogue(t)) => Err(t),
            Err(_) => unreachable!("submit returns its own task on rejection"),
        }
    }
}

pub(in crate::game_server::bots::companions) fn begin(
    world: &LoadedWorldData,
    state: &mut WorldState,
    cid: u64,
    id: i64,
    channel: Channel,
    text: &str,
    commands: bool,
) -> bool {
    if text.is_empty() || text.chars().count() > MAX_TURN_TEXT_CHARS {
        return false;
    }
    let Some(b) = allowed(state, cid, id, channel) else {
        return false;
    };
    let session = &state.sessions[&cid];
    let actor = session.actor.as_ref().expect("in-world session has an actor");
    let initial = js::read_for_question(text);
    let orders = if commands && initial.is_none() {
        tools::Menu::offer(world, state, cid, b, channel, text)
    } else {
        None
    };
    // A deterministic answer to an exact balance or equipment question is
    // cheaper, and a model cannot silently change the item's quantity.
    if (orders.is_none() && js::matches_world_command(text))
        || initial.as_ref().is_some_and(|r| r.direct_answer)
        || (orders.is_none() && js::wants_equipment(&text.to_lowercase()))
    {
        return false;
    }
    let pending = state
        .sim
        .inference
        .as_ref()
        .is_none_or(|g| g.active().any(|work| work.connection() == Some(cid)));
    if pending {
        return false;
    }
    let language = &state.sim.config.bot_population.speech_language;
    let language = if Language::new(language, text).russian {
        "ru"
    } else {
        language
    };
    let context = json!({
        "channel":channel.key(),
        "speaker":actor.name,
        "bot":{"name":b.name,"level":b.level,"classId":b.class_id,"role":b.role,"activity":b.activity,
            "region":b.current_region,"target":if b.activity=="hunting"{Some(&b.mob_name)}else{None},
            "persona":b.persona.map(|p|json!({"drive":p.drive,"archetype":p.archetype})),
            "hp":b.hp.round(),"maxHp":b.max_hp.round(),"mp":b.mp.round(),"maxMp":b.max_mp.round()},
    });
    let system = format!(
        "{} {} You may use up to two read-only tools. Never promise a game action or say you have executed one. Return blank query and topic, entityId 0 and page 1 when unused. Keep the chat line short. {}",
        dialogue_style(Some(language)),
        js::KNOWLEDGE_GROUNDING_PROMPT,
        js::knowledge_descriptors()
            .iter()
            .map(|(name, desc)| format!("{name} {desc}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let mut messages = vec![
        json!({"role":"system","content":system}),
        json!({"role":"system","content":context.to_string()}),
    ];
    if let Some(menu) = &orders {
        messages.push(json!({"role":"system","content":
          "Only choose an order if the speaker explicitly requests that exact change. Copy its action and option from the list. Use option 0 for say, none or a read. Never claim an action succeeded. The game sends the result. For orders leave reply, topic and query blank, entityId 0 and page 1."}));
        messages.push(json!({"role":"system","content":menu.description().to_string()}));
    }
    let recent: Vec<_> = session
        .bot_dialogue
        .recent(actor.char_id, channel, state.epoch_now_ms())
        .filter(|t| t.bot == id)
        .take(4)
        .collect();
    if channel == Channel::Tell
        && recent.len() < 4
        && let Some(reader) = &state.sim.inventory_reader
    {
        let before = recent
            .last()
            .map_or_else(|| state.epoch_now_ms().saturating_add(1), |t| t.at);
        if let Ok(old) = reader.private_turns(actor.char_id, id, before, 4 - recent.len()) {
            for (question, answer) in old {
                messages.push(json!({"role":"user","content":question}));
                messages.push(json!({"role":"assistant","content":answer}));
            }
        }
    }
    for t in recent.into_iter().rev() {
        messages.push(json!({"role":"user","content":t.question}));
        messages.push(json!({"role":"assistant","content":t.answer}));
    }
    messages.push(json!({"role":"user","content":text}));
    let token = Arc::new(());
    let Some(g) = state.sim.inference.as_ref() else {
        return false;
    };
    let audit = g.report(
        id,
        Some(actor.char_id),
        channel.event(),
        channel.key(),
        state.epoch_now_ms(),
        false,
    );
    let mut job = Box::new(Utterance {
        audit,
        cid,
        player: actor.char_id,
        bot: id,
        channel,
        token: std::sync::Arc::clone(&token),
        name: b.name.clone(),
        question: text.to_owned(),
        messages,
        seen: Vec::new(),
        rounds: 0,
        answer_only: false,
        orders,
        fallback: knowledge::reply(Some(world), state, cid, b, channel, text),
    });
    if let Some(r) = initial {
        job.answer_only = r.answer_only;
        job.push_read(world, state, b, &Decision::from_question(r));
    }
    if job.send(state).is_err() {
        return false;
    }
    state
        .sessions
        .get_mut(&cid)
        .expect("active connection has a session")
        .bot_dialogue
        .current = Some(token);
    true
}

pub(in crate::game_server::bots) fn finish(
    rt: &crate::game_server::GameRuntime,
    state: &mut WorldState,
    mut job: Box<Utterance>,
    data: Option<Value>,
    out: &mut Vec<OutboundCmd>,
) {
    let world = &rt.world_data;
    let now = state.epoch_now_ms();
    let Some(b) = job.current(state) else {
        state
            .sim
            .living
            .record_model_turn(job.audit.finish(now, "actor_changed"));
        return;
    };
    let mut outcome = if data.is_none() {
        "fallback"
    } else {
        "success"
    };
    let result = data.as_ref().and_then(Decision::parse);
    let answer = match result {
        Some(d) if d.action == "say" => Some(d.reply),
        Some(d) if d.action == "none" => {
            outcome = "silent";
            None
        }
        Some(d) if d.option > 0 => match tools::execute(rt, state, &mut job, &d, out) {
            Ok(line) => {
                outcome = "native_order";
                line
            }
            Err(reason) => {
                outcome = reason;
                let ru = Language::new(
                    &state.sim.config.bot_population.speech_language,
                    &job.question,
                )
                .russian;
                Some(
                    if ru {
                        "Повтори, пожалуйста, приказ."
                    } else {
                        "Please repeat the order."
                    }
                    .to_owned(),
                )
            }
        },
        Some(d) if !job.answer_only && job.rounds < 4 && job.seen.len() < 2 => {
            job.push_read(world, state, b, &d);
            match job.send(state) {
                Ok(()) => return,
                Err(t) => {
                    job = t;
                    outcome = "budget"
                }
            }
            Some(std::mem::take(&mut job.fallback))
        }
        _ => Some(std::mem::take(&mut job.fallback)),
    };
    state
        .sessions
        .get_mut(&job.cid)
        .expect("active connection has a session")
        .bot_dialogue
        .current = None;
    state
        .sim
        .living
        .record_model_turn(job.audit.finish(now, outcome));
    if let Some(line) = answer {
        record(state, job.bot, job.player, Interaction::Chat);
        deliver(
            state,
            job.cid,
            job.bot,
            job.channel,
            &job.question,
            Some(&line),
            out,
        );
    }
}
