//! Result messages are bound to the original character, socket, party and
//! cast. A request is durable before MP is spent. Successful release appends
//! to that same turn even when other tells arrived during the wind-up.
use super::super::orders::Service;
use super::*;
use crate::persistence::bot_chat::Exchange;
use l2_bot_ai_core::dialogue_policy as policy;

#[derive(Debug, Default)]
pub(super) struct Chatter {
    events: Vec<policy::PartyChatEventIn>,
    credits: Vec<((i64, i64, u32), i64)>,
    sequence: u32,
    last: f64,
}
impl Chatter {
    pub(super) fn first_credit(&mut self, key: (i64, i64, u32), now: i64) -> bool {
        self.credits
            .retain(|(_, at)| (0..60_000).contains(&now.saturating_sub(*at)));
        if self.credits.iter().any(|(k, _)| *k == key) {
            return false;
        }
        if self.credits.len() >= 100 {
            self.credits.remove(0);
        }
        self.credits.push((key, now));
        true
    }

    fn select(
        &mut self,
        key: String,
        priority: &str,
        dedupe: Option<f64>,
        templates: &[String],
        now: i64,
    ) -> Option<String> {
        // The JS policy reserves timestamp 0 for a missing event.
        // A freshly started or manually stepped world can be at tick zero.
        let at = now.max(0) as f64 + 1.;
        if self.last > at {
            *self = Self::default();
        }
        let result = policy::party_chat_prepare(
            &self.events,
            self.last,
            self.sequence,
            priority,
            dedupe,
            &key,
            None,
            templates,
            at,
        );
        if !result.expired_keys.is_empty() {
            self.events
                .retain(|e| at - e.at <= policy::PARTY_CHAT_EVENT_HISTORY_MS);
        }
        if !result.allowed {
            return None;
        }
        self.sequence = result.next_sequence;
        self.last = at;
        self.events.retain(|e| e.key != key);
        if self.events.len() >= 64 {
            self.events.remove(0);
        }
        self.events.push(policy::PartyChatEventIn { key, at });
        Some(result.chosen_text)
    }
}

#[derive(Debug, Clone)]
pub(in crate::game_server::bots) struct Feedback {
    pub(in crate::game_server::bots) target: i64,
    bot: i64,
    cid: u64,
    pid: Option<u64>,
    body: std::sync::Arc<()>,
    lang: Language,
    until: i64,
    turn: Exchange,
}

impl Feedback {
    pub(in crate::game_server::bots::companions) fn begin(
        state: &mut WorldState,
        cid: u64,
        bot: i64,
        target: i64,
        channel: Channel,
        text: &str,
    ) -> Option<Box<Self>> {
        let pid = state.sessions.get(&cid)?.party_id?;
        Self::new(state, cid, bot, target, channel, text, Some(pid))
    }

    pub(in crate::game_server::bots::companions) fn nearby(
        state: &mut WorldState,
        cid: u64,
        bot: i64,
        target: i64,
        channel: Channel,
        text: &str,
    ) -> Option<Box<Self>> {
        if !matches!(channel, Channel::Tell | Channel::Local) {
            return None;
        }
        Self::new(state, cid, bot, target, channel, text, None)
    }

    fn new(
        state: &mut WorldState,
        cid: u64,
        bot: i64,
        target: i64,
        channel: Channel,
        text: &str,
        pid: Option<u64>,
    ) -> Option<Box<Self>> {
        let body = std::sync::Arc::clone(&state.sessions.get(&cid)?.bot_dialogue.body);
        let now = state.epoch_now_ms();
        let turn = Exchange::new(target, bot, channel.key(), text, None, now)?;
        state.sim.living.enqueue_dialogue(turn.clone(), false);
        Some(Box::new(Self {
            target,
            bot,
            cid,
            pid,
            body,
            turn,
            lang: Language::new(&state.sim.config.bot_population.speech_language, text),
            until: now.saturating_add(policy::PARTY_CHAT_RESULT_TIMEOUT_MS as i64),
        }))
    }

    pub(in crate::game_server::bots) fn outside_party(&self) -> bool {
        self.pid.is_none()
    }

    pub(in crate::game_server::bots) fn present(
        &self,
        state: &WorldState,
        bot: i64,
        target: i64,
    ) -> bool {
        let Some(s) = state.sessions.get(&self.cid) else {
            return false;
        };
        self.bot == bot
            && self.target == target
            && state.char_to_conn.get(&target) == Some(&self.cid)
            && std::sync::Arc::ptr_eq(&self.body, &s.bot_dialogue.body)
            && s.actor.as_ref().is_some_and(|a| a.char_id == target)
            && s.phase == crate::game_server::ConnPhase::InWorld
            && match self.pid {
                Some(pid) => {
                    s.party_id == Some(pid)
                        && state
                            .sim
                            .parties
                            .members_of(pid)
                            .is_some_and(|m| m.contains(&bot) && m.contains(&target))
                }
                None => {
                    s.known_bots.contains(&bot)
                        && state.sim.living.bot_visibility.is_tracked(bot)
                        && state.sim.parties.group_for_char(bot).is_none()
                }
            }
    }

    pub(in crate::game_server::bots) fn confirm(
        self,
        world: &LoadedWorldData,
        state: &mut WorldState,
        kind: Service,
        skill: u32,
        out: &mut Vec<OutboundCmd>,
    ) {
        let now = state.epoch_now_ms();
        let target = self.target;
        if now >= self.until || !self.present(state, self.bot, target) {
            return;
        }
        let Some(session) = state.sessions.get_mut(&self.cid) else {
            return;
        };
        let Some(actor) = session.actor.as_ref().filter(|a| a.char_id == target) else {
            return;
        };
        let Some(&index) = state.sim.living.by_id.get(&self.bot) else {
            return;
        };
        let who = &actor.name;
        let name = world
            .skill_def(skill)
            .map(|s| s.name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Support");
        let t = self.lang;
        let (key, templates) = match kind {
            Service::Heal => (
                format!("direct-heal:{target}:{skill}"),
                if t.russian {
                    [
                        format!("{who}, лечение сработало."),
                        format!("{who}, подлечил тебя."),
                    ]
                } else {
                    [
                        t.fill("{0}, {1} landed.", &[who.clone(), name.into()]),
                        t.fill("{0}, you're healed.", std::slice::from_ref(who)),
                    ]
                },
            ),
            Service::Buff => (
                format!("direct-support:{target}:{skill}"),
                if t.russian {
                    [
                        format!("{who}, на тебе {name}."),
                        format!("{name} действует на {who}."),
                    ]
                } else {
                    [
                        t.fill("{0} is up on {1}.", &[name.into(), who.clone()]),
                        t.fill("{0} has {1} now.", &[who.clone(), name.into()]),
                    ]
                },
            ),
        };
        let Some(line) = session
            .bot_dialogue
            .chatter
            .select(key, "direct", None, &templates, now)
        else {
            return;
        };
        let packet = encode_speak(
            self.bot as i32,
            CHAT_TELL,
            &state.sim.living.bots[index].name,
            &line,
        );
        queue_send(&mut state.sessions, self.cid, &packet, out);
        credit(state, self.bot, target, skill);
        state
            .sim
            .living
            .enqueue_dialogue(self.turn.answered(&line), true);
    }
}

/// JS grants credit once per spell and target per minute. Keep that
/// short-term filter on the real leader, never in the cold population.
fn credit(state: &mut WorldState, bot: i64, target: i64, skill: u32) {
    let Some((_, g)) = state.sim.parties.group_for_char(bot) else {
        return;
    };
    let leader = g.roster.leader();
    if !g.roster.contains(target)
        || (target != leader && !state.sim.living.by_id.contains_key(&target))
    {
        return;
    }
    let Some(&cid) = state.char_to_conn.get(&leader) else {
        return;
    };
    let now = state.epoch_now_ms();
    if let Some(s) = state.sessions.get_mut(&cid)
        && s.actor.as_ref().is_some_and(|a| a.char_id == leader)
        && s.bot_dialogue
            .chatter
            .first_credit((bot, target, skill), now)
    {
        super::super::record(
            state,
            bot,
            leader,
            super::super::Interaction::SupportedParty,
        );
    }
}

#[derive(Clone, Copy)]
pub(in crate::game_server) enum Notice {
    Emergency(u32),
    Revived,
    OutOfMana,
    Add(u32),
}

/// Select a single line per event for all companions of one player.
/// No formatting or timers for purely autonomous fights.
pub(in crate::game_server) fn announce(
    state: &mut WorldState,
    bot: i64,
    target: i64,
    event: Notice,
    out: &mut Vec<OutboundCmd>,
) {
    let Some(&index) = state.sim.living.by_id.get(&bot) else {
        return;
    };
    let b = &state.sim.living.bots[index];
    if b.activity != "party_companion" || bot == target || b.dead {
        return;
    }
    let Some((pid, g)) = state.sim.parties.group_for_char(bot) else {
        return;
    };
    let leader = g.roster.leader();
    if !g.roster.contains(target) {
        return;
    }
    let Some(&cid) = state.char_to_conn.get(&leader) else {
        return;
    };
    let Some(s) = state.sessions.get(&cid).filter(|s| {
        s.party_id == Some(pid) && s.actor.as_ref().is_some_and(|a| a.char_id == leader)
    }) else {
        return;
    };
    let now = state.epoch_now_ms();
    let lang = Language::new(&state.sim.config.bot_population.speech_language, "");
    let name = g
        .names
        .get(&target)
        .map(String::as_str)
        .unwrap_or("the party");
    let line =
        |en: &str, ru: &str| lang.fill(if lang.russian { ru } else { en }, &[name.to_owned()]);
    let (key, delay, templates) =
        match event {
            Notice::Emergency(_) => (
                format!("emergency-heal:{target}"),
                None,
                [
                    line(
                        "Emergency heal landed on {0}.",
                        "Экстренное лечение сработало на {0}.",
                    ),
                    line("{0} is stabilized.", "{0}, подлечил тебя."),
                ],
            ),
            Notice::Revived => (
                format!("resurrection:{target}"),
                None,
                [
                    line("{0} is back up.", "{0} снова в строю."),
                    line("Resurrection landed on {0}.", "Воскресил {0}."),
                ],
            ),
            Notice::OutOfMana => (
                format!("heal-low-mp:{target}"),
                Some(30_000.),
                [
                    line(
                        "No MP for a heal on {0}.",
                        "Не хватает маны на лечение {0}.",
                    ),
                    line(
                        "I need MP before I can heal {0}.",
                        "Нужна мана, чтобы вылечить {0}.",
                    ),
                ],
            ),
            Notice::Add(npc) => {
                if s.target_id == Some(npc as i32)
                    || s.combat.auto_target_id == Some(npc)
                    || s.combat.pending_hit.is_some_and(|h| h.target_id == npc)
                    || s.combat
                        .active_cast
                        .as_ref()
                        .is_some_and(|c| c.target_id == npc)
                    || (target != leader
                        && !state.sim.living.by_id.get(&target).is_some_and(|&i| {
                            matches!(state.sim.living.bots[i].role.as_str(), "healer" | "buffer")
                        }))
                {
                    return;
                }
                let Some(mob) = state.npc_world.npcs.get(&npc).filter(|n| {
                    !n.dead && n.combat.is_some_and(|c| i64::from(c.target_id) == target)
                }) else {
                    return;
                };
                let monster = &mob.template.name;
                (
                    format!("add:{npc}:{target}"),
                    Some(45_000.),
                    [
                        lang.fill(
                            if lang.russian {
                                "На {0} напал {1}."
                            } else {
                                "Add on {0}: {1}."
                            },
                            &[name.into(), monster.clone()],
                        ),
                        lang.fill(
                            if lang.russian {
                                "{0} атакует {1}, помогите!"
                            } else {
                                "{0} is on {1} — assist."
                            },
                            &[monster.clone(), name.into()],
                        ),
                    ],
                )
            }
        };
    let Some(line) = state
        .sessions
        .get_mut(&cid)
        .expect("active connection has a session")
        .bot_dialogue
        .chatter
        .select(key, "critical", delay, &templates, now)
    else {
        return;
    };
    let packet = encode_speak(bot as i32, party::CHAT_PARTY, &b.name, &line);
    if party::relay_bot_reply(state, bot, leader, &packet, out) {
        match event {
            Notice::Emergency(skill) => credit(state, bot, target, skill),
            Notice::Revived => credit(state, bot, target, 0),
            _ => {}
        }
    }
}

/// Raid announcements share the party cooldown with urgent tactical notices.
pub(in crate::game_server::bots) fn raid_line(
    state: &mut WorldState,
    leader: i64,
    bot: i64,
    event: &l2_bot_ai_core::pvp_clan_policy::RaidChatterDecision,
    seed: u64,
    out: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(&cid) = state.char_to_conn.get(&leader) else {
        return false;
    };
    let Some((pid, group)) = state.sim.parties.group_for_char(bot) else {
        return false;
    };
    if group.roster.leader() != leader
        || !state.sessions.get(&cid).is_some_and(|ses| {
            ses.party_id == Some(pid) && ses.actor.as_ref().is_some_and(|a| a.char_id == leader)
        })
    {
        return false;
    }
    let values = event
        .hp_arg
        .map(|hp| vec![("hp".into(), hp.to_string())])
        .unwrap_or_default();
    let key = format!("party.raid.{}", event.topic);
    let Some(text) = chatter::party_line(state, bot, &key, &values, &[], seed) else {
        return false;
    };
    let now = state.epoch_now_ms();
    let Some(line) = state
        .sessions
        .get_mut(&cid)
        .expect("active connection has a session")
        .bot_dialogue
        .chatter
        .select(
            event.announce_key.clone(),
            &event.priority,
            None,
            &[text],
            now,
        )
    else {
        return false;
    };
    let l = &state.sim.living;
    let packet = encode_speak(
        bot as i32,
        party::CHAT_PARTY,
        &l.bots[l.by_id[&bot]].name,
        &line,
    );
    party::relay_bot_reply(state, bot, leader, &packet, out)
}
